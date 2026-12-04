//! Runs the parser over the example corpus and writes docs/gap-report.md; with
//! `--ladder`, runs the compiler's conformance ladder and writes docs/ladder.md.
//!
//!   cargo run -p patina-corpus                        (from the repository root)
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
//! Scripts must parse. Decided fragments should parse; the ones that don't show grammar
//! that is missing or ambiguous. Rejected fragments the parser accepts are worth a look.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use patina_syntax::{Mode, parse};

struct Failure {
    path: String,
    line: u32,
    col: u32,
    message: String,
    source_line: String,
}

#[derive(Default)]
struct Tally {
    ok: usize,
    failed: Vec<Failure>,
}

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
    let examples = root.join("examples");
    let mut files = Vec::new();
    walk(&examples, &mut files);
    files.sort();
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

    let mut scripts = Tally::default();
    let mut mistakes = Tally::default();
    let mut mistakes_caught: Vec<(String, u32, u32)> = Vec::new();
    let mut decided = Tally::default();
    let mut proposed = Tally::default();
    let mut rejected_accepted: Vec<String> = Vec::new();
    let mut rejected_refused = 0usize;
    let mut data_files = 0usize;
    let mut features: BTreeMap<&'static str, (usize, usize)> = BTreeMap::new();

    for path in &files {
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let rel = rel
            .trim_start_matches("../")
            .trim_start_matches("./")
            .to_string();
        let rel = match rel.find("examples/") {
            Some(i) => rel[i..].to_string(),
            None => rel,
        };
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext != "pta" {
            if ext == "ron" || ext == "toml" {
                data_files += 1;
            }
            continue;
        }
        let src = fs::read_to_string(path).expect("read");
        let in_mistakes = rel.contains("/mistakes/");
        let in_decisions = rel.starts_with("examples/decisions/");
        let mode = if in_decisions {
            Mode::Fragment
        } else {
            Mode::File
        };
        let result = parse(&src, mode);
        let failure = |e: &patina_syntax::SyntaxError| Failure {
            path: rel.clone(),
            line: e.line,
            col: e.col,
            message: e.message.clone(),
            source_line: src
                .lines()
                .nth(e.line.saturating_sub(1) as usize)
                .unwrap_or("")
                .trim()
                .to_string(),
        };

        if in_decisions {
            let status = rel
                .rsplit('/')
                .next()
                .unwrap_or("")
                .split('.')
                .rev()
                .nth(1)
                .unwrap_or("");
            match (status, &result) {
                ("decided", Ok(p)) => {
                    decided.ok += 1;
                    for f in &p.features {
                        features.entry(f).or_default().1 += 1;
                    }
                }
                ("decided", Err(e)) => decided.failed.push(failure(e)),
                ("proposed", Ok(_)) => proposed.ok += 1,
                ("proposed", Err(e)) => proposed.failed.push(failure(e)),
                ("rejected", Ok(_)) => rejected_accepted.push(rel.clone()),
                ("rejected", Err(_)) => rejected_refused += 1,
                _ => {}
            }
        } else if in_mistakes {
            match &result {
                Ok(_) => mistakes.ok += 1,
                Err(e) => {
                    let expect =
                        fs::read_to_string(path.with_extension("expect.json")).unwrap_or_default();
                    let expected_line = json_number(&expect, "line").unwrap_or(0);
                    mistakes_caught.push((rel.clone(), e.line, expected_line));
                    mistakes.failed.push(failure(e));
                }
            }
        } else {
            match &result {
                Ok(p) => {
                    scripts.ok += 1;
                    for f in &p.features {
                        features.entry(f).or_default().0 += 1;
                    }
                }
                Err(e) => scripts.failed.push(failure(e)),
            }
        }
    }

    let mut r = String::new();
    let _ = writeln!(r, "# Gap report\n");
    let _ = writeln!(
        r,
        "Generated by `cargo run -p patina-corpus` from `examples/`; don't edit by hand. It runs the"
    );
    let _ = writeln!(
        r,
        "draft parser (`crates/patina-syntax`, following `docs/grammar.md`) over every script and"
    );
    let _ = writeln!(r, "design fragment, and lists what doesn't fit.\n");
    let _ = writeln!(r, "| | Parse | Don't parse |\n|---|---|---|");
    let _ = writeln!(
        r,
        "| Example scripts (must parse) | {} | {} |",
        scripts.ok,
        scripts.failed.len()
    );
    let _ = writeln!(
        r,
        "| Decided fragments (should parse) | {} | {} |",
        decided.ok,
        decided.failed.len()
    );
    let _ = writeln!(
        r,
        "| Proposed fragments | {} | {} |",
        proposed.ok,
        proposed.failed.len()
    );
    let _ = writeln!(
        r,
        "| Rejected fragments (needn't parse) | {} | {} |",
        rejected_accepted.len(),
        rejected_refused
    );
    let _ = writeln!(
        r,
        "| Mistake files (syntax mistakes shouldn't parse) | {} | {} |",
        mistakes.ok,
        mistakes.failed.len()
    );
    let _ = writeln!(
        r,
        "\n{data_files} data files (`.ron`, `.toml`) aren't Patina and were skipped.\n"
    );

    section(
        &mut r,
        "Example scripts that don't parse",
        "Each is a gap in the grammar or a parser bug.",
        &scripts.failed,
    );
    let decided_total = decided.ok + decided.failed.len();
    let (noise, gaps): (Vec<Failure>, Vec<Failure>) = decided
        .failed
        .into_iter()
        .partition(|f| noise_reason(f).is_some());
    grouped(
        &mut r,
        "Decided fragments that don't parse",
        "Syntax a decision uses that the grammar doesn't cover yet, grouped by what the parser expected.",
        &gaps,
    );
    let _ = writeln!(r, "## Fragment noise\n");
    let _ = writeln!(
        r,
        "Decided fragments that fail for reasons that aren't gaps: data or studio output shown beside code, match arms or fields shown without what surrounds them, or `…` standing for a whole block.\n"
    );
    if noise.is_empty() {
        let _ = writeln!(r, "None.\n");
    }
    for f in &noise {
        let _ = writeln!(
            r,
            "- `{}:{}`: {}",
            f.path,
            f.line,
            noise_reason(f).unwrap_or("")
        );
    }
    let _ = writeln!(r);
    section(
        &mut r,
        "Proposed fragments that don't parse",
        "",
        &proposed.failed,
    );

    let _ = writeln!(r, "## Mistakes the parser catches\n");
    let _ = writeln!(
        r,
        "Most deliberate mistakes are for the checker (types, names, rules). These ones are already syntax errors. \"Same line\" means the parser stops where the expected error points.\n"
    );
    if mistakes_caught.is_empty() {
        let _ = writeln!(r, "None.\n");
    } else {
        for (p, got, want) in &mistakes_caught {
            let same = if got == want { " (same line)" } else { "" };
            let _ = writeln!(r, "- `{p}`: stops at line {got}{same}");
        }
        let _ = writeln!(r);
    }

    let _ = writeln!(r, "## Rejected fragments the parser accepts\n");
    let _ = writeln!(
        r,
        "Most options were rejected for what they mean, not how they're written, so the parser accepting them is expected. Look for ones rejected *because* of their syntax.\n"
    );
    let _ = writeln!(
        r,
        "<details><summary>{} fragments</summary>\n",
        rejected_accepted.len()
    );
    for p in &rejected_accepted {
        let _ = writeln!(r, "- `{p}`");
    }
    let _ = writeln!(r, "\n</details>\n");

    let _ = writeln!(r, "## Constructs used\n");
    let _ = writeln!(
        r,
        "How often each grammar construct appears in the example scripts and in decided fragments. A construct that only fragments use has no full example yet.\n"
    );
    let _ = writeln!(r, "| Construct | Scripts | Fragments |\n|---|---|---|");
    for (f, (s, d)) in &features {
        let _ = writeln!(r, "| `{f}` | {s} | {d} |");
    }

    fs::write(root.join("docs").join("gap-report.md"), r).expect("write report");
    println!(
        "scripts {}/{} parse · decided fragments {}/{} ({} gaps, {} noise) · proposed {}/{} · rejected accepted {} · mistakes caught by parser {}",
        scripts.ok,
        scripts.ok + scripts.failed.len(),
        decided.ok,
        decided_total,
        gaps.len(),
        noise.len(),
        proposed.ok,
        proposed.ok + proposed.failed.len(),
        rejected_accepted.len(),
        mistakes.failed.len()
    );
    for f in &scripts.failed {
        println!(
            "SCRIPT {}:{}:{}: {}\n    {}",
            f.path, f.line, f.col, f.message, f.source_line
        );
    }
}

/// Why a fragment failure is presentation rather than a grammar gap, if it is.
fn noise_reason(f: &Failure) -> Option<&'static str> {
    let line = f.source_line.as_str();
    if f.message.starts_with("unexpected character") {
        return Some("not code: studio output or prose");
    }
    if f.message.ends_with("found `=>`") {
        return Some("match arms shown without their `match`");
    }
    if f.message.ends_with("found `:`") {
        let starts_with_field = line.split(':').next().is_some_and(|w| {
            let w = w.trim_start_matches('(').trim();
            !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c == '_')
        });
        if starts_with_field {
            return Some("fields or data shown without what surrounds them");
        }
    }
    if f.message.ends_with("found end of line") && line.contains('…') {
        return Some("`…` stands for a whole block");
    }
    None
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn json_number(json: &str, key: &str) -> Option<u32> {
    let i = json.find(&format!("\"{key}\""))?;
    let rest = &json[i..];
    let rest = &rest[rest.find(':')? + 1..];
    rest.trim_start()
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

fn section(r: &mut String, title: &str, intro: &str, fails: &[Failure]) {
    let _ = writeln!(r, "## {title}\n");
    if !intro.is_empty() {
        let _ = writeln!(r, "{intro}\n");
    }
    if fails.is_empty() {
        let _ = writeln!(r, "None.\n");
        return;
    }
    for f in fails {
        let _ = writeln!(
            r,
            "- `{}:{}:{}`: {}\n  `{}`",
            f.path,
            f.line,
            f.col,
            f.message,
            f.source_line.replace('`', "'")
        );
    }
    let _ = writeln!(r);
}

fn grouped(r: &mut String, title: &str, intro: &str, fails: &[Failure]) {
    let _ = writeln!(r, "## {title}\n\n{intro}\n");
    if fails.is_empty() {
        let _ = writeln!(r, "None.\n");
        return;
    }
    let mut groups: BTreeMap<String, Vec<&Failure>> = BTreeMap::new();
    for f in fails {
        let key = f
            .message
            .split(", found")
            .next()
            .unwrap_or(&f.message)
            .to_string();
        groups.entry(key).or_default().push(f);
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    for (key, fs_) in groups {
        let _ = writeln!(r, "### {} ({})\n", key, fs_.len());
        for f in fs_ {
            let _ = writeln!(
                r,
                "- `{}:{}`: {}\n  `{}`",
                f.path,
                f.line,
                f.message,
                f.source_line.replace('`', "'")
            );
        }
        let _ = writeln!(r);
    }
}
