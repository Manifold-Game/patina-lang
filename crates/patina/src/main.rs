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
//!
//! What a build does is in the library (`patina::driver`); this file parses the
//! arguments, prints what a build says and waits between polls.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use patina::disk::RealDisk;
use patina::driver::{Outcome, Session};
use patina_host::HostBundle;
use patina_manifold::Backend;

fn usage() -> ! {
    eprintln!(
        "usage: patina build|check|watch <mod folder> [--engine <engine checkout>] [--with <mod folder>]... [--emit pir]"
    );
    std::process::exit(2)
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

/// Every source file the build reads, with when it last changed.
fn sources(dir: &Path) -> Vec<(PathBuf, Option<SystemTime>)> {
    let mut files = Vec::new();
    walk(&dir.join("scripts"), ".pta", &mut files);
    walk(&dir.join("assets/ui"), ".ui.ron", &mut files);
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let t = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
            (p, t)
        })
        .collect()
}

/// Print what a build said. True when it built.
fn report(out: &Outcome) -> bool {
    for d in &out.diagnostics {
        eprintln!("{d}");
    }
    for n in &out.notes {
        eprintln!("{n}");
    }
    if let Some(pir) = &out.pir {
        print!("{pir}");
    }
    if out.built {
        println!("{}", out.summary);
    } else {
        eprintln!("{}", out.summary);
    }
    out.built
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
    let started = Instant::now();
    let bundle = HostBundle::read_manifold_checkout(&engine)?;
    let backend = Arc::new(Backend::new(bundle)?);
    eprintln!(
        "patina: host bundle from {} (contract {}) read in {} ms",
        engine.display(),
        backend.resolved.version,
        started.elapsed().as_millis()
    );
    let mut session = Session::open(Rc::new(RealDisk), backend, &dir, &with)?;
    match cmd.as_str() {
        "build" => Ok(if report(&session.build(true, emit_pir)?) {
            0
        } else {
            1
        }),
        "check" => Ok(if report(&session.build(false, emit_pir)?) {
            0
        } else {
            1
        }),
        "watch" => {
            report(&session.build(true, emit_pir)?);
            let mut seen = sources(&dir);
            println!("patina: watching {} (Ctrl+C to stop)", dir.display());
            loop {
                std::thread::sleep(Duration::from_millis(100));
                let now = sources(&dir);
                if now == seen {
                    continue;
                }
                seen = now;
                match session.build(true, false) {
                    Ok(out) => {
                        report(&out);
                    }
                    Err(e) => eprintln!("patina: {e}"),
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
