//! A gizmo writes no `[[extends]]` (proofs-d, rung 18): gizmos wait for the Studio,
//! so a build of a mod with a `gizmo for` leaves `mod.toml` as it was, where a brush
//! adds `enki:brush` to it.

mod review_driver_support;

use std::rc::Rc;

use patina::disk::MemDisk;
use review_driver_support::{backend, root, session};

const MOD_TOML: &str = "[package]
id = \"hinges\"
name = \"hinges\"
display_name = \"Hinges\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"hinges.component.wasm\"
";

#[test]
fn a_gizmo_writes_no_extends() {
    let Some(backend) = backend() else { return };
    let disk = Rc::new(MemDisk::new());
    disk.put("mod/mod.toml", MOD_TOML);
    for (to, from) in [
        (
            "mod/scripts/hinge.pta",
            "examples/scripts/01-door/hinge.pta",
        ),
        (
            "mod/scripts/hinge_gizmo.pta",
            "examples/scripts/10-scatter-brush/hinge_gizmo.pta",
        ),
    ] {
        disk.put(to, std::fs::read(root().join(from)).unwrap());
    }
    disk.put(
        "mod/assets.txt",
        std::fs::read(root().join("examples/assets.txt")).unwrap(),
    );
    let mut s = session(&disk, &backend, &[]);
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    let written = disk.take_written();
    assert!(
        !written.iter().any(|w| w == "mod/mod.toml"),
        "the manifest is never written: {written:?}"
    );
    assert_eq!(disk.text("mod/mod.toml").unwrap(), MOD_TOML);
    assert!(!disk.text("mod/mod.toml").unwrap().contains("[[extends]]"));
}
