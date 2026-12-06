//! `patina`: build, check and watch a Patina mod for Manifold.
//!
//! ```text
//! patina build <mod folder> [--engine <engine checkout>] [--with <mod folder>]... [--emit pir]
//! patina check <mod folder> [--engine <engine checkout>] [--with <mod folder>]...
//! patina watch <mod folder> [--engine <engine checkout>] [--with <mod folder>]...
//! patina publish <mod folder> [--engine <engine checkout>] [--with <mod folder>]... [--cargo-mod <path>] [--allow-uncompared] [--strip-debug]
//! patina fmt [--check] [paths]
//! patina lsp [--engine <engine checkout>] [--with <mod folder>]...
//! patina --version
//! ```
//!
//! `fmt` formats scripts and needs no engine (`patina::fmt`).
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
//! `publish` builds as `build --ship` does, then has the engine's packer make the
//! delivery `<id>.mod` beside `mod.toml`, with its browser form: `cargo mod publish` of
//! the installed `cargo-mod` (or the one `--cargo-mod` names), for the host bundle's SDK.
//! The packer refuses a mod whose parity gate could not compare a case unless
//! `--allow-uncompared` is given, which the published receipt records.
//!
//! The host bundle comes from an engine checkout: `--engine`, or the
//! `PATINA_MANIFOLD_ENGINE` environment variable. An installed `patina` carries the
//! bundle of each SDK it supports and the engine's packer beside it
//! (`patina::install`): with neither named, a mod is checked against its SDK's bundle
//! (`[package] sdk`), and `publish` runs the packer installed beside the binary before
//! the one on the `PATH`. `--version` lists them.
//!
//! What a build does is in the library (`patina::driver`); this file parses the
//! arguments, prints what a build says and waits between polls.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use patina::disk::RealDisk;
use patina::driver::{EngineCheckout, Outcome, Session, Watcher};
use patina::publish::CargoMod;

fn usage() -> ! {
    eprintln!(
        "usage: patina build|check|watch|publish <mod folder> [--engine <engine checkout>] [--with <mod folder>]... [--dependent <mod folder>]... [--emit pir] [--ship] [--cargo-mod <path>] [--allow-uncompared] [--strip-debug]\n       patina fmt [--check] [paths]\n       patina lsp [--engine <engine checkout>] [--with <mod folder>]...\n       patina --version"
    );
    std::process::exit(2)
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
    if cmd == "--version" || cmd == "-V" || cmd == "version" {
        print!("{}", patina::install::describe());
        return Ok(0);
    }
    if cmd == "fmt" {
        let (mut out, mut err) = (std::io::stdout().lock(), std::io::stderr().lock());
        return Ok(patina::fmt::run(&args[1..], &mut out, &mut err));
    }
    // The language server, on stdin and stdout (`patina::lsp`).
    if cmd == "lsp" {
        return patina::lsp::run(&args[1..]);
    }
    let mut dir = None;
    let mut engine = std::env::var_os("PATINA_MANIFOLD_ENGINE").map(PathBuf::from);
    let mut emit_pir = false;
    let mut ship = false;
    let mut cargo_mod = None;
    let mut allow_uncompared = false;
    let mut strip_debug = false;
    let mut with: Vec<PathBuf> = Vec::new();
    let mut dependents: Vec<PathBuf> = Vec::new();
    let mut it = args.iter().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--engine" => engine = it.next().map(PathBuf::from),
            "--emit" => emit_pir = it.next().is_some_and(|x| x == "pir"),
            "--with" => with.extend(it.next().map(PathBuf::from)),
            // A mod of the session that depends on this one: built again with it,
            // and an edit that breaks it is refused at its call sites [X6; Q40].
            "--dependent" if cmd == "watch" => dependents.extend(it.next().map(PathBuf::from)),
            // The component as it is shipped: without its names. A build's alone:
            // a watched mod keeps them, for the traps in its log.
            "--ship" if cmd == "build" => ship = true,
            // The engine's packer: the installed `cargo-mod` unless named.
            "--cargo-mod" if cmd == "publish" => {
                cargo_mod = Some(it.next().map(PathBuf::from).unwrap_or_else(|| usage()))
            }
            "--allow-uncompared" if cmd == "publish" => allow_uncompared = true,
            // A release without its file names and lines (dec:1790-1791).
            "--strip-debug" if cmd == "publish" => strip_debug = true,
            other if dir.is_none() => dir = Some(PathBuf::from(other)),
            _ => usage(),
        }
    }
    let dir = dir.unwrap_or_else(|| usage());
    // Named, or the installed SDK the mod is built for.
    let engine = match engine.or_else(|| patina::install::engine_for_mod(&dir)) {
        Some(e) => e,
        None => {
            let track = patina::install::track_of_mod(&dir);
            return Err(match (patina::install::root(), track) {
                (Some(root), Some(t)) => format!(
                    "this patina carries no SDK {t} (it has: {}): install the patina for SDK {t}, or name an engine checkout with --engine",
                    patina::install::sdks(&root).join(", ")
                ),
                _ => "name the engine checkout with --engine or PATINA_MANIFOLD_ENGINE".into(),
            });
        }
    };
    let started = Instant::now();
    let host = Rc::new(EngineCheckout(engine.clone()));
    let mut session = Session::open(Rc::new(RealDisk), host, &dir, &with)?;
    session.ship = ship;
    session.strip_debug = strip_debug;
    eprintln!(
        "patina: host bundle from {} (contract {}) read in {} ms",
        engine.display(),
        session.db.backend.bundle().description.contract_version,
        started.elapsed().as_millis()
    );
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
        "publish" => {
            // Named, else the one installed beside this binary, else the `PATH`'s.
            let mut packer = match cargo_mod
                .or_else(|| patina::install::root().and_then(|r| patina::install::packer(&r)))
            {
                Some(p) => CargoMod::at(p),
                None => CargoMod::installed(),
            };
            packer.allow_uncompared = allow_uncompared;
            let published = session.publish(&packer)?;
            report(&published.build);
            for line in &published.packer {
                eprintln!("{line}");
            }
            if published.archive.is_some() {
                println!("{}", published.summary);
                Ok(0)
            } else {
                eprintln!("{}", published.summary);
                Ok(1)
            }
        }
        "watch" => {
            let mut opened = Vec::new();
            for d in &dependents {
                let mut its_with = vec![dir.clone()];
                its_with.extend(with.iter().cloned());
                opened.push(Session::open(
                    Rc::new(RealDisk),
                    Rc::new(EngineCheckout(engine.clone())),
                    d,
                    &its_with,
                )?);
            }
            report(&session.build_with_dependents(&mut opened)?);
            println!("patina: watching {} (Ctrl+C to stop)", dir.display());
            let mut watcher = Watcher::new(session);
            watcher.dependents = opened;
            let started = Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(100));
                match watcher.poll(started.elapsed()) {
                    Some(Ok(out)) => {
                        report(&out);
                    }
                    Some(Err(e)) => eprintln!("patina: {e}"),
                    None => {}
                }
            }
        }
        _ => usage(),
    }
}

fn main() {
    // The compiler runs on a thread whose stack the code names (call K), so what
    // fits is the same on every platform.
    let built = std::thread::Builder::new()
        .name("patina".into())
        .stack_size(patina::driver::BUILD_STACK)
        .spawn(run)
        .expect("a thread to build on")
        .join();
    match built {
        Ok(Ok(code)) => std::process::exit(code),
        Ok(Err(e)) => {
            eprintln!("patina: {e}");
            std::process::exit(2);
        }
        // The thread panicked: its message is already printed.
        Err(_) => std::process::exit(101),
    }
}
