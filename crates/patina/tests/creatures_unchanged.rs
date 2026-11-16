//! Nothing unused costs a byte (rung 12, spec section 4): a mod with no hook, no
//! brain call, no `Carrier`, no `given`, no `Container` and no `Outcome` is byte for
//! byte what `main` builds. The test mods are built as `patina build` builds them
//! (their folders, with the mods they depend on given), and each one's component
//! and its shipped form (without the names) are pinned at what `main` (`be904c2`)
//! gives against the same engine. Fails without an engine.

mod review_driver_support;

use std::path::PathBuf;
use std::rc::Rc;

use patina::disk::RealDisk;
use patina::driver::{FixedHost, Session};
use review_driver_support::backend;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Test mod `name`, built with the folders of `with`: its component's bytes and
/// its shipped bytes.
fn built(
    backend: &std::sync::Arc<patina_manifold::Backend>,
    name: &str,
    with: &[&str],
) -> (usize, usize) {
    let mods = root().join("tests/mods");
    let with: Vec<PathBuf> = with.iter().map(|w| mods.join(w)).collect();
    let host = Rc::new(FixedHost::new(std::sync::Arc::clone(backend)));
    let mut s = Session::open(Rc::new(RealDisk), host, &mods.join(name), &with)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    let out = s
        .build(false, false)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(out.built, "{name}: {:#?}", out.diagnostics);
    let component = out.component.expect("a component");
    let shipped = patina_manifold::ship::without_names(&component).expect("it reads back");
    (component.len(), shipped.len())
}

/// The mods, each with what it depends on.
const MODS: [(&str, &[&str]); 8] = [
    ("patina-nova", &["base-standins"]),
    ("patina-belt", &["base-standins"]),
    ("patina-grapple", &["base-standins"]),
    ("patina-towers", &["test-patina"]),
    ("patina-coin", &["test-patina"]),
    ("patina-auction", &["test-patina"]),
    ("patina-crops", &[]),
    ("patina-beltworks", &["base-standins"]),
];

#[test]
fn mods_without_creatures_are_what_main_builds() {
    let Some(backend) = backend() else { return };
    let got: Vec<(&str, (usize, usize))> = MODS
        .iter()
        .map(|(name, with)| (*name, built(&backend, name, with)))
        .collect();
    for (name, (component, shipped)) in &got {
        eprintln!("bytes: {name}: {component} ({shipped} shipped)");
    }
    assert_eq!(got, MAIN);
}

/// What `main` (`be904c2`) builds of each, against the same engine.
const MAIN: [(&str, (usize, usize)); 8] = [
    ("patina-nova", (41_081, 31_691)),
    ("patina-belt", (31_034, 23_478)),
    ("patina-grapple", (29_408, 22_151)),
    ("patina-towers", (76_908, 63_425)),
    ("patina-coin", (36_685, 27_979)),
    ("patina-auction", (57_767, 47_050)),
    ("patina-crops", (39_932, 31_955)),
    ("patina-beltworks", (38_000, 29_355)),
];
