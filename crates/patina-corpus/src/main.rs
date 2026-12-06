//! Runs the compiler's conformance ladder and writes docs/ladder.md, or checks the
//! decisions' proofs.
//!
//!   cargo run -p patina-corpus -- --ladder            writes docs/ladder.md
//!   cargo run -p patina-corpus -- --ladder --check    writes nothing; exit 1 when a
//!                                                     rung is lower than docs/ladder.md
//!   cargo run -p patina-corpus -- --ladder --only conformance/A1
//!                                                     climbs that folder alone, prints
//!                                                     its report, writes nothing
//!   cargo run -p patina-corpus -- --proofs            checks every decision's proof
//!                                                     and writes docs/decision-proofs.md
//!
//! The ladder needs the host bundle of an engine checkout: `PATINA_MANIFOLD_ENGINE`,
//! or the checkout linked at `engine/`, and the base library's packs: a manifold-base
//! checkout, `PATINA_MANIFOLD_BASE` or linked at `base/`. Without them it stops (exit 2). `--no-engine`
//! asks for rung 1 alone: it prints the rung, compares it when `--check` is given,
//! and never writes docs/ladder.md, which would lose the other rungs.
//!
//! The ladder's first rung is the parser's: every example script must parse. (The
//! gap report this tool once wrote ran the grammar's first recogniser over the
//! corpus; the recogniser is gone and rung 1 measures the parser instead.)

use std::fs;
use std::path::{Path, PathBuf};

use patina_corpus::{ladder, proofs};

/// Run the ladder as the arguments ask; the process's exit code.
fn climb(root: &Path, files: &[PathBuf], check: bool, no_engine: bool, only: bool) -> i32 {
    let engine = std::env::var_os("PATINA_MANIFOLD_ENGINE")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("engine"));
    let backend = if no_engine {
        None
    } else {
        if !engine.join("crates/manifold-wit/wit/host.json").exists() {
            eprintln!(
                "ladder: no engine at {}: rungs 2 to 4 need its host bundle. Set \
                 PATINA_MANIFOLD_ENGINE to a Manifold checkout (or link one at engine/), or \
                 pass --no-engine for rung 1 alone",
                engine.display()
            );
            return 2;
        }
        match ladder::backend(&engine) {
            Ok(b) => Some(b),
            Err(e) => {
                eprintln!("ladder: {e}");
                return 2;
            }
        }
    };
    // The base library's packs, which the examples build on [K10a]: needed with the
    // engine, as the rungs that check against it name what the packs declare.
    let base = ladder::base_checkout(root);
    if backend.is_some() && base.is_none() {
        eprintln!(
            "ladder: no base library at {}: rungs 2 to 4 need its packs. Set \
             PATINA_MANIFOLD_BASE to a manifold-base checkout (or link one at base/), or \
             pass --no-engine for rung 1 alone",
            root.join("base").display()
        );
        return 2;
    }
    let climbed = ladder::run(root, files, backend.as_ref(), base.as_deref());
    let report = climbed.report();
    if only {
        print!("{report}");
        let failed = [
            &climbed.parses,
            &climbed.checks,
            &climbed.mistakes,
            &climbed.compiles,
        ]
        .iter()
        .any(|r| !r.fail.is_empty());
        return i32::from(failed);
    }
    let path = root.join("docs").join("ladder.md");
    if check {
        let committed = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("ladder: {}: {e}", path.display());
                return 2;
            }
        };
        let lower = ladder::compare(&committed, &report);
        for l in &lower {
            eprintln!("ladder: {l}");
        }
        if !lower.is_empty() {
            eprintln!("ladder: lower than docs/ladder.md; nothing written");
            return 1;
        }
        println!("ladder: holds ({})", climbed.counts());
        return 0;
    }
    if no_engine {
        // Rung 1 alone is no ladder to keep: writing it would lose the others.
        print!("{report}");
        return 0;
    }
    fs::write(&path, report).expect("write the ladder");
    println!("wrote docs/ladder.md ({})", climbed.counts());
    0
}

/// `--proofs`: check every decision's proof and write docs/decision-proofs.md.
fn proofs_mode(root: &Path) -> i32 {
    let checked = proofs::run(root);
    for p in &checked.problems {
        eprintln!("proofs: {p}");
    }
    fs::write(root.join("docs/decision-proofs.md"), checked.report())
        .expect("write the proofs report");
    println!("wrote docs/decision-proofs.md ({})", checked.counts());
    i32::from(!checked.problems.is_empty())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ladder_mode = args.iter().any(|a| a == "--ladder");
    let root = args
        .iter()
        .enumerate()
        .find(|(i, a)| !a.starts_with("--") && (*i == 0 || args[i - 1] != "--only"))
        .map(|(_, a)| a)
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    if ladder_mode {
        let check = args.iter().any(|a| a == "--check");
        let no_engine = args.iter().any(|a| a == "--no-engine");
        let mut files = ladder::corpus_files(&root);
        // `--only <prefix>` (any number): climb those files alone, print the report
        // and write nothing, for checking a folder while it is written.
        let only: Vec<String> = args
            .windows(2)
            .filter(|w| w[0] == "--only")
            .map(|w| w[1].trim_end_matches('/').to_string())
            .collect();
        if !only.is_empty() {
            files.retain(|p| {
                let rel = p
                    .strip_prefix(&root)
                    .unwrap_or(p)
                    .to_string_lossy()
                    .replace('\\', "/");
                only.iter()
                    .any(|o| rel == *o || rel.starts_with(&format!("{o}/")))
            });
        }
        std::process::exit(climb(&root, &files, check, no_engine, !only.is_empty()));
    }
    if args.iter().any(|a| a == "--proofs") {
        std::process::exit(proofs_mode(&root));
    }
    eprintln!("patina-corpus: pass --ladder or --proofs (see the crate's documentation)");
    std::process::exit(2);
}
