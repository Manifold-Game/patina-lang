//! The scripts of `tests/mods/patina-proofs-b`, whose e2e is
//! `e2e/manifold/tests/proofs_b_engine.rs` (decision-proofs, unit r4/proofs-b),
//! build against Manifold's real host bundle with no error. Fails without an engine.

mod review_backend_support;

use review_backend_support::*;

const SCRIPTS: [&str; 5] = ["clock", "fussy", "bell", "doors", "ticker"];

#[test]
fn the_proofs_b_mods_scripts_build() {
    let Some(backend) = backend() else { return };
    let texts: Vec<(String, String)> = SCRIPTS
        .iter()
        .map(|s| {
            (
                format!("{s}.pta"),
                read(&format!("tests/mods/patina-proofs-b/scripts/{s}.pta")),
            )
        })
        .collect();
    let files: Vec<(&str, &str)> = texts
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let b = build(&backend, &files);
    let errors: Vec<_> = b
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| format!("{}: {} {}", d.file, d.code, d.message))
        .collect();
    assert_eq!(errors, Vec::<String>::new());
    assert!(b.linked.is_some(), "it links");
}
