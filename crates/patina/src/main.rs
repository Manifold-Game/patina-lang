//! `patina`: build, check and watch a Patina mod for Manifold.
//!
//! ```text
//! patina build <mod folder> [--engine <engine checkout>] [--with <mod folder>]... [--emit pir]
//! patina check <mod folder> [--engine <engine checkout>] [--with <mod folder>]...
//! patina watch <mod folder> [--engine <engine checkout>] [--with <mod folder>]...
//! ```
//!
//! The assets a script names (`@test:brass_key`) are the mod's own and those of the
//! mods named with `--with`: the entries of their `data/` folders and their
//! `assets.txt`.
//!
//! A mod folder holds `mod.toml`, its scripts under `scripts/`, and its data and
//! assets as any Manifold mod does. `build` writes the component named by `mod.toml`
//! (`[package] wasm`) and `contract.toml` beside it, which is what the engine loads
//! with `--dev-mod`; `watch` rebuilds on every save, and the engine's code watch
//! reloads the running game with its state kept. A save that does not compile writes
//! nothing, so the game keeps the last code that compiled.
//!
//! The host bundle comes from an engine checkout: `--engine`, or the
//! `PATINA_MANIFOLD_ENGINE` environment variable.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use patina_db::{Build, Db};
use patina_host::HostBundle;
use patina_manifold::Backend;
use patina_manifold::package::{ShapeLedger, write_atomic};
use patina_syntax::LineIndex;

struct ModFolder {
    dir: PathBuf,
    id: String,
    wasm: String,
}

fn usage() -> ! {
    eprintln!(
        "usage: patina build|check|watch <mod folder> [--engine <engine checkout>] [--with <mod folder>]... [--emit pir]"
    );
    std::process::exit(2)
}

/// `[package]`'s `id` and `wasm` from `mod.toml`.
fn read_mod(dir: &Path) -> Result<ModFolder, String> {
    let path = dir.join("mod.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut section = String::new();
    let (mut id, mut wasm) = (None, None);
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line.trim_matches(['[', ']']).to_string();
            continue;
        }
        if section != "package" {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let v = v.trim().trim_matches('"').to_string();
            match k.trim() {
                "id" => id = Some(v),
                "wasm" => wasm = Some(v),
                _ => {}
            }
        }
    }
    let id = id.ok_or_else(|| format!("{}: no [package] id", path.display()))?;
    let wasm = wasm.unwrap_or_else(|| format!("{}.component.wasm", id.replace('-', "_")));
    Ok(ModFolder {
        dir: dir.to_path_buf(),
        id,
        wasm,
    })
}

fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, ext, out);
        } else if p.to_string_lossy().ends_with(ext) {
            out.push(p);
        }
    }
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Every source file the build reads, with when it last changed.
fn sources(m: &ModFolder) -> Vec<(PathBuf, Option<SystemTime>)> {
    let mut files = Vec::new();
    walk(&m.dir.join("scripts"), ".pta", &mut files);
    walk(&m.dir.join("assets/ui"), ".ui.ron", &mut files);
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let t = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
            (p, t)
        })
        .collect()
}

/// The assets the mod can name: its own data's and `assets.txt`'s, and those of the
/// mods given with `--with`.
fn assets(dirs: &[PathBuf]) -> patina_sema::Assets {
    let mut assets = patina_sema::Assets::default();
    for dir in dirs {
        let mut files = Vec::new();
        walk(&dir.join("data"), ".ron", &mut files);
        for p in files {
            if let Ok(text) = std::fs::read_to_string(&p) {
                patina_manifold::assets::add_data_file(&mut assets, &rel(dir, &p), &text);
            }
        }
        if let Ok(text) = std::fs::read_to_string(dir.join("assets.txt")) {
            patina_manifold::assets::add_listed(&mut assets, &text);
        }
    }
    patina_manifold::assets::finish(&mut assets);
    assets
}

fn load(db: &mut Db, m: &ModFolder) -> Result<(), String> {
    for (p, _) in sources(m) {
        let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let r = rel(&m.dir, &p);
        if r.ends_with(".pta") {
            db.set_file(&r, text);
        } else {
            db.set_screen(&r, text);
        }
    }
    Ok(())
}

fn ledger_path(m: &ModFolder) -> PathBuf {
    m.dir.join(".patina/shapes.txt")
}

fn print_diagnostics(db: &Db, build: &Build) {
    for d in &build.diagnostics {
        let text = db
            .file(&d.file)
            .or_else(|| db.screen(&d.file))
            .unwrap_or("");
        eprintln!("{}", d.render(&LineIndex::new(text)));
    }
}

/// Build once; write the package when it compiles. True when it did.
fn build_once(db: &mut Db, m: &ModFolder, write: bool, emit_pir: bool) -> Result<bool, String> {
    let ledger = ShapeLedger::read(&std::fs::read_to_string(ledger_path(m)).unwrap_or_default());
    let started = Instant::now();
    let build = db.build(&m.id, &ledger);
    let took = started.elapsed();
    print_diagnostics(db, &build);
    let Some(linked) = &build.linked else {
        let errors = build.diagnostics.iter().filter(|d| d.is_error()).count();
        eprintln!(
            "patina: {} has {errors} error(s); nothing written, so the game keeps the last code that compiled",
            m.id
        );
        return Ok(false);
    };
    if emit_pir {
        for f in &linked.pir.functions {
            if !f.name.starts_with("patina.") && f.name != "cabi_realloc" {
                print!("{}", patina_ir::print::function(f));
            }
        }
    }
    if write {
        std::fs::create_dir_all(m.dir.join(".patina")).map_err(|e| e.to_string())?;
        write_atomic(&ledger_path(m), build.ledger.text().as_bytes())?;
        // Data the scripts declare (`pub amount Coins` is an amount kind).
        for (rel, text) in &linked.data_files {
            let path = m.dir.join(rel);
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            write_atomic(&path, text.as_bytes())?;
        }
        // The summary first: the engine's watch reads the component and checks it
        // against the summary.
        write_atomic(
            &m.dir.join("contract.toml"),
            linked.contract_toml.as_bytes(),
        )?;
        write_atomic(&m.dir.join(&m.wasm), &linked.component)?;
    }
    let s = build.stats;
    println!(
        "patina: built {} in {} ms ({} KiB; parsed {}, checked {} reused {}, lowered {} reused {}){}",
        m.id,
        took.as_millis(),
        linked.component.len().div_ceil(1024),
        s.parsed,
        s.checked,
        s.checks_reused,
        s.lowered,
        s.lowers_reused,
        if write {
            format!(" -> {}", m.dir.join(&m.wasm).display())
        } else {
            String::new()
        }
    );
    Ok(true)
}

fn run() -> Result<i32, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().cloned() else {
        usage()
    };
    let mut dir = None;
    let mut engine = std::env::var_os("PATINA_MANIFOLD_ENGINE").map(PathBuf::from);
    let mut emit_pir = false;
    let mut with: Vec<PathBuf> = Vec::new();
    let mut it = args.iter().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--engine" => engine = it.next().map(PathBuf::from),
            "--emit" => emit_pir = it.next().is_some_and(|x| x == "pir"),
            "--with" => with.extend(it.next().map(PathBuf::from)),
            other if dir.is_none() => dir = Some(PathBuf::from(other)),
            _ => usage(),
        }
    }
    let dir = dir.unwrap_or_else(|| usage());
    let engine =
        engine.ok_or("name the engine checkout with --engine or PATINA_MANIFOLD_ENGINE")?;
    let m = read_mod(&dir)?;
    let started = Instant::now();
    let bundle = HostBundle::read_manifold_checkout(&engine)?;
    let backend = Arc::new(Backend::new(bundle)?);
    eprintln!(
        "patina: host bundle from {} (contract {}) read in {} ms",
        engine.display(),
        backend.resolved.version,
        started.elapsed().as_millis()
    );
    let mut db = Db::new(backend);
    if let Ok(text) = std::fs::read_to_string(m.dir.join("mod.toml")) {
        db.set_uses(patina_manifold::package::uses_of_mod_toml(&text));
    }
    let mut asset_dirs = vec![m.dir.clone()];
    asset_dirs.extend(with);
    db.set_assets(assets(&asset_dirs));
    load(&mut db, &m)?;
    match cmd.as_str() {
        "build" => Ok(if build_once(&mut db, &m, true, emit_pir)? {
            0
        } else {
            1
        }),
        "check" => Ok(if build_once(&mut db, &m, false, emit_pir)? {
            0
        } else {
            1
        }),
        "watch" => {
            build_once(&mut db, &m, true, emit_pir)?;
            let mut seen = sources(&m);
            println!("patina: watching {} (Ctrl+C to stop)", m.dir.display());
            loop {
                std::thread::sleep(Duration::from_millis(100));
                let now = sources(&m);
                if now == seen {
                    continue;
                }
                // Files that went away leave the build.
                for (p, _) in &seen {
                    if !now.iter().any(|(q, _)| q == p) {
                        db.remove_file(&rel(&m.dir, p));
                    }
                }
                seen = now;
                if let Err(e) = load(&mut db, &m) {
                    eprintln!("patina: {e}");
                    continue;
                }
                if let Err(e) = build_once(&mut db, &m, true, false) {
                    eprintln!("patina: {e}");
                }
            }
        }
        _ => usage(),
    }
}

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("patina: {e}");
            std::process::exit(2);
        }
    }
}
