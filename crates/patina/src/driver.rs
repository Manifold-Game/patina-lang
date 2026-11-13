//! Building a mod folder: what `patina build`, `check` and `watch` do, as a library
//! the tests call. The command line (`main.rs`) parses arguments, prints what a build
//! says and sleeps between polls; everything else is here.
//!
//! A [`Session`] is one mod folder being built, once or again and again: it holds the
//! incremental database across builds. Every file goes through a [`Disk`].

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use patina_db::{Db, Stats};
use patina_manifold::Backend;
use patina_manifold::package::ShapeLedger;
use patina_sema::Diagnostic;
use patina_syntax::LineIndex;

use crate::disk::{Disk, Reads, Text};

/// A mod folder, as its `mod.toml` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModFolder {
    pub dir: PathBuf,
    pub id: String,
    /// The component's file name (`[package] wasm`).
    pub wasm: String,
}

/// `[package]`'s `id` and `wasm` from a `mod.toml`'s text.
pub fn package_of_mod_toml(text: &str) -> (Option<String>, Option<String>) {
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
    (id, wasm)
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

fn read_error(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// What one build did.
pub struct Outcome {
    /// It compiled, and was written when the build writes.
    pub built: bool,
    /// The build's diagnostics.
    pub raw: Vec<Diagnostic>,
    /// The same as the command line prints them.
    pub diagnostics: Vec<String>,
    /// What the driver itself has to say, a line each.
    pub notes: Vec<String>,
    /// The line that sums the build up.
    pub summary: String,
    /// The lowered functions as text, when asked for.
    pub pir: Option<String>,
    pub stats: Stats,
}

impl Outcome {
    pub fn errors(&self) -> usize {
        self.raw.iter().filter(|d| d.is_error()).count()
    }

    pub fn codes(&self) -> Vec<&'static str> {
        self.raw.iter().map(|d| d.code).collect()
    }
}

/// One mod folder being built.
pub struct Session {
    disk: Rc<dyn Disk>,
    with: Vec<PathBuf>,
    pub m: ModFolder,
    pub db: Db,
    /// The scripts and screens the database holds, by path in the mod.
    held: BTreeSet<String>,
}

impl Session {
    /// Open the mod folder `dir`; `with` are the mods whose assets it may name.
    pub fn open(
        disk: Rc<dyn Disk>,
        backend: Arc<Backend>,
        dir: &Path,
        with: &[PathBuf],
    ) -> Result<Self, String> {
        let mut s = Session {
            disk,
            with: with.to_vec(),
            m: ModFolder {
                dir: dir.to_path_buf(),
                id: String::new(),
                wasm: String::new(),
            },
            db: Db::new(backend),
            held: BTreeSet::new(),
        };
        let disk = Rc::clone(&s.disk);
        let reads = Reads::new(&*disk);
        s.read_mod(&reads)?;
        s.read_assets(&reads);
        Ok(s)
    }

    pub fn ledger_path(&self) -> PathBuf {
        self.m.dir.join(".patina/shapes.txt")
    }

    pub fn component_path(&self) -> PathBuf {
        self.m.dir.join(&self.m.wasm)
    }

    /// `mod.toml`: the mod's id, its component's name and the permissions it uses.
    fn read_mod(&mut self, reads: &Reads<'_>) -> Result<(), String> {
        let path = self.m.dir.join("mod.toml");
        let text = match reads.text(&path).map_err(|e| read_error(&path, e))? {
            Text::Utf8(t) => t,
            Text::Missing => return Err(format!("{}: no such file", path.display())),
            Text::NotUtf8 { .. } => return Err(format!("{}: not UTF-8 text", path.display())),
        };
        let (id, wasm) = package_of_mod_toml(&text);
        let id = id.ok_or_else(|| format!("{}: no [package] id", path.display()))?;
        self.m.wasm = wasm.unwrap_or_else(|| format!("{}.component.wasm", id.replace('-', "_")));
        self.m.id = id;
        self.db
            .set_uses(patina_manifold::package::uses_of_mod_toml(&text));
        Ok(())
    }

    /// The assets the mod can name: its own data's and `assets.txt`'s, and those of
    /// the mods given with `--with`.
    fn read_assets(&mut self, reads: &Reads<'_>) {
        let mut assets = patina_sema::Assets::default();
        let dirs = std::iter::once(&self.m.dir).chain(&self.with);
        for dir in dirs {
            for p in reads.walk(&dir.join("data"), ".ron") {
                if let Ok(Text::Utf8(text)) = reads.text(&p) {
                    patina_manifold::assets::add_data_file(&mut assets, &rel(dir, &p), &text);
                }
            }
            if let Ok(Text::Utf8(text)) = reads.text(&dir.join("assets.txt")) {
                patina_manifold::assets::add_listed(&mut assets, &text);
            }
        }
        patina_manifold::assets::finish(&mut assets);
        self.db.set_assets(assets);
    }

    /// The mod's scripts and screens, as the folder has them now.
    fn read_sources(&mut self, reads: &Reads<'_>) -> Result<(), String> {
        let mut files = reads.walk(&self.m.dir.join("scripts"), ".pta");
        files.extend(reads.walk(&self.m.dir.join("assets/ui"), ".ui.ron"));
        let mut now = BTreeSet::new();
        for p in files {
            let text = match reads.text(&p).map_err(|e| read_error(&p, e))? {
                Text::Utf8(t) => t,
                // It went away between the listing and the read.
                Text::Missing => continue,
                Text::NotUtf8 { .. } => {
                    return Err(format!(
                        "{}: stream did not contain valid UTF-8",
                        p.display()
                    ));
                }
            };
            let r = rel(&self.m.dir, &p);
            if r.ends_with(".pta") {
                self.db.set_file(&r, text);
            } else {
                self.db.set_screen(&r, text);
            }
            now.insert(r);
        }
        // Files that went away leave the build.
        for gone in self.held.difference(&now) {
            self.db.remove_file(gone);
        }
        self.held = now;
        Ok(())
    }

    fn render(&self, d: &Diagnostic) -> String {
        let text = self
            .db
            .file(&d.file)
            .or_else(|| self.db.screen(&d.file))
            .unwrap_or("");
        d.render(&LineIndex::new(text))
    }

    /// Build once. With `write`, a build that compiles writes the package: the shape
    /// ledger, the data the scripts declare, the contract summary, then the
    /// component. A build that does not compile writes nothing, so a running game
    /// keeps the last code that compiled.
    pub fn build(&mut self, write: bool, emit_pir: bool) -> Result<Outcome, String> {
        let disk = Rc::clone(&self.disk);
        let reads = Reads::new(&*disk);
        self.read_sources(&reads)?;
        let ledger_path = self.ledger_path();
        let ledger = match reads.text(&ledger_path) {
            Ok(Text::Utf8(t)) => ShapeLedger::read(&t),
            _ => ShapeLedger::default(),
        };
        let started = Instant::now();
        let build = self.db.build(&self.m.id, &ledger);
        let took = started.elapsed();
        let diagnostics: Vec<String> = build.diagnostics.iter().map(|d| self.render(d)).collect();
        let mut out = Outcome {
            built: false,
            diagnostics,
            notes: Vec::new(),
            summary: String::new(),
            pir: None,
            stats: build.stats,
            raw: build.diagnostics,
        };
        let Some(linked) = &build.linked else {
            out.summary = format!(
                "patina: {} has {} error(s); nothing written, so the game keeps the last code that compiled",
                self.m.id,
                out.errors()
            );
            return Ok(out);
        };
        if emit_pir {
            let mut pir = String::new();
            for f in &linked.pir.functions {
                if !f.name.starts_with("patina.") && f.name != "cabi_realloc" {
                    pir.push_str(&patina_ir::print::function(f));
                }
            }
            out.pir = Some(pir);
        }
        if write {
            disk.write(&ledger_path, build.ledger.text().as_bytes())?;
            // Data the scripts declare (`pub amount Coins` is an amount kind).
            for (rel, text) in &linked.data_files {
                disk.write(&self.m.dir.join(rel), text.as_bytes())?;
            }
            // The summary first: the engine's watch reads the component and checks it
            // against the summary.
            disk.write(
                &self.m.dir.join("contract.toml"),
                linked.contract_toml.as_bytes(),
            )?;
            disk.write(&self.component_path(), &linked.component)?;
        }
        let s = build.stats;
        out.built = true;
        out.summary = format!(
            "patina: built {} in {} ms ({} KiB; parsed {}, checked {} reused {}, lowered {} reused {}){}",
            self.m.id,
            took.as_millis(),
            linked.component.len().div_ceil(1024),
            s.parsed,
            s.checked,
            s.checks_reused,
            s.lowered,
            s.lowers_reused,
            if write {
                format!(" -> {}", self.component_path().display())
            } else {
                String::new()
            }
        );
        Ok(out)
    }
}
