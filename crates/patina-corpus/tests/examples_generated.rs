//! `examples/` is generated from the design sketchbook (`design/sketchbook.html`) by
//! `tools/export_corpus.js`: change the sketchbook and export again, never an example
//! by hand. This test runs the generator into a folder of its own and fails on any file
//! that differs from the one in `examples/`, or that one side has and the other hasn't,
//! so a hand edit fails the suite rather than surprising the next export.
//!
//! It needs Node (`node` on the `PATH`). Without it the test fails;
//! `PATINA_SKIP_NODE_TESTS=1` is the one way to skip it, and it says so.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every file under `dir`, by its path in it (with `/`), and its text with line ends
/// as `\n` (a Windows checkout may hold `\r\n`).
fn files(dir: &Path) -> BTreeMap<String, String> {
    fn walk(top: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(top, &p, out);
            } else {
                let rel = p
                    .strip_prefix(top)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let text = std::fs::read_to_string(&p).unwrap().replace("\r\n", "\n");
                out.insert(rel, text);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

#[test]
fn the_examples_are_what_the_sketchbook_exports() {
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("examples-export");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let run = std::process::Command::new("node")
        .arg(root().join("tools/export_corpus.js"))
        .arg(&out)
        .output();
    let run = match run {
        Ok(run) => run,
        Err(e) if std::env::var_os("PATINA_SKIP_NODE_TESTS").is_some_and(|v| v == "1") => {
            eprintln!("PATINA_SKIP_NODE_TESTS=1: skipped, nothing checked (node: {e})");
            return;
        }
        Err(e) => panic!(
            "node didn't run ({e}): this test runs tools/export_corpus.js; install Node, or set \
             PATINA_SKIP_NODE_TESTS=1 to skip it"
        ),
    };
    assert!(
        run.status.success(),
        "the export failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    // A mistake whose anchor or good text isn't in its script is skipped, not written.
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(!stderr.contains("skip mistake"), "{stderr}");

    // What the generator writes: `scripts/`, `decisions/`, `INDEX.md` and
    // `corpus.json`. The rest of `examples/` (its README, the corpus's asset keys and
    // host names) is kept by hand.
    let generated = |path: &str| {
        path.starts_with("scripts/")
            || path.starts_with("decisions/")
            || path == "INDEX.md"
            || path == "corpus.json"
    };
    let exported = files(&out);
    let kept: BTreeMap<String, String> = files(&root().join("examples"))
        .into_iter()
        .filter(|(path, _)| generated(path))
        .collect();
    let mut wrong = Vec::new();
    for (path, text) in &kept {
        match exported.get(path) {
            None => wrong.push(format!(
                "examples/{path}: not in the sketchbook (add it as a view, then export)"
            )),
            Some(t) if t != text => wrong.push(format!(
                "examples/{path}: differs from the sketchbook's (change the sketchbook, then export)"
            )),
            Some(_) => {}
        }
    }
    for path in exported.keys().filter(|p| !kept.contains_key(*p)) {
        wrong.push(format!(
            "examples/{path}: the sketchbook has it, examples/ hasn't (export again)"
        ));
    }
    assert!(
        wrong.is_empty(),
        "examples/ isn't what `node tools/export_corpus.js` writes:\n{}",
        wrong.join("\n")
    );
}
