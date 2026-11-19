//! The formatter over every `.pta` in the repository: the owner's examples are already
//! formatted (but for those the spec lists), and formatting any file twice is
//! formatting it once.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every `.pta` under `dir`, sorted.
fn scripts(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name();
            if p.is_dir() {
                if name != "target" && !name.to_string_lossy().starts_with('.') {
                    stack.push(p);
                }
            } else if p.extension().is_some_and(|x| x == "pta") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn rel(p: &Path) -> String {
    p.strip_prefix(root().canonicalize().unwrap())
        .or_else(|_| p.strip_prefix(root()))
        .unwrap_or(p)
        .display()
        .to_string()
        .replace('\\', "/")
}

/// The first line that differs, for a readable failure.
fn first_change(a: &str, b: &str) -> String {
    let (la, lb): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let i = (0..la.len().max(lb.len()))
        .find(|&i| la.get(i) != lb.get(i))
        .unwrap_or(0);
    format!(
        "line {}:\n  - {:?}\n  + {:?}",
        i + 1,
        la.get(i).unwrap_or(&""),
        lb.get(i).unwrap_or(&"")
    )
}

/// The example scripts that break a decided rule, or that this branch's parser can't
/// read yet (spec "Examples that break a decided rule"). Each changes, or is refused,
/// for the reason given.
const LISTED: &[(&str, &str)] = &[
    ("examples/scripts/08-grapple/grapple.pta", "R1"),
    ("examples/scripts/08-grapple/grapple_rope.pta", "R1"),
    ("examples/scripts/11-questbook/tasks.pta", "R2"),
    (
        "examples/scripts/10-scatter-brush/hinge_gizmo.pta",
        "parser",
    ),
    (
        "examples/scripts/10-scatter-brush/scatter_trees.pta",
        "parser",
    ),
    ("examples/scripts/10-scatter-brush/strata.pta", "parser"),
];

#[test]
fn the_owner_s_examples_are_formatted_already() {
    let root = root().canonicalize().unwrap();
    let mut problems = Vec::new();
    let mut n = 0;
    for p in scripts(&root.join("examples/scripts")) {
        if p.components().any(|c| c.as_os_str() == "mistakes") {
            continue;
        }
        n += 1;
        let name = rel(&p);
        let src = std::fs::read_to_string(&p).unwrap();
        let listed = LISTED.iter().find(|(f, _)| *f == name).map(|(_, why)| *why);
        match (patina_fmt::format(&src), listed) {
            (Ok(out), None) if out == src => {}
            (Ok(out), None) => problems.push(format!(
                "{name} would change at {}",
                first_change(&src, &out)
            )),
            (Err(e), None) => problems.push(format!("{name}: {e}")),
            (Ok(out), Some("R1" | "R2")) if out != src => {}
            (Err(patina_fmt::FormatError::Syntax { .. }), Some("parser")) => {}
            (r, Some(why)) => {
                problems.push(format!("{name} is listed ({why}) but formats as {r:?}"))
            }
        }
    }
    assert!(n >= 28, "found only {n} example scripts");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn formatting_twice_is_formatting_once_over_the_corpus() {
    let root = root().canonicalize().unwrap();
    let mut problems = Vec::new();
    let (mut formatted, mut unreadable) = (0, 0);
    for p in scripts(&root) {
        let name = rel(&p);
        if name.starts_with("engine/") || name.starts_with("e2e/manifold/target") {
            continue;
        }
        let src = std::fs::read_to_string(&p).unwrap();
        match patina_fmt::format(&src) {
            Ok(once) => {
                formatted += 1;
                match patina_fmt::format(&once) {
                    Ok(twice) if twice == once => {}
                    Ok(twice) => problems.push(format!(
                        "{name}: a second pass changes {}",
                        first_change(&once, &twice)
                    )),
                    Err(e) => problems.push(format!("{name}: the formatted file fails: {e}")),
                }
            }
            Err(patina_fmt::FormatError::Syntax { .. }) => unreadable += 1,
            Err(e) => problems.push(format!("{name}: {e}")),
        }
    }
    assert!(
        formatted >= 100,
        "formatted only {formatted} files ({unreadable} unreadable)"
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
