//! The driver's tests start from a test mod's sources, never from what a build left
//! in its folder: a folder a build ran in copies onto the tests' disk as the folder
//! did before the build. The build here is the real one, so what it writes is what
//! `patina build` writes, whatever that comes to be.

mod review_driver_support;

use std::collections::BTreeMap;
use std::path::PathBuf;

use patina::disk::MemDisk;
use review_driver_support::{
    backend, copy_dir, frost_with, grapple_with, koth_with, open, snapshot,
};

/// A folder of the system's temporary folder, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "patina-driver-sources-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The files of the disk's `mod/` folder.
fn the_mod(disk: &MemDisk) -> BTreeMap<String, Vec<u8>> {
    snapshot(disk)
        .into_iter()
        .filter(|(p, _)| p.starts_with("mod/"))
        .collect()
}

#[test]
fn a_folder_a_build_ran_in_copies_as_it_did_before_the_build() {
    let Some(backend) = backend() else { return };
    let frost = frost_with();
    let grapple = grapple_with();
    let koth = koth_with();
    for (name, with) in [
        ("patina-counter", vec![]),
        ("patina-door", vec!["test-patina"]),
        ("patina-coin", vec!["test-patina"]),
        ("patina-koth", koth.iter().map(String::as_str).collect()),
        ("patina-frost", frost.iter().map(String::as_str).collect()),
        (
            "patina-grapple",
            grapple.iter().map(String::as_str).collect(),
        ),
        ("patina-probes", vec!["base-standins"]),
    ] {
        let (disk, mut s) = open(&backend, name, &with);
        let before = the_mod(&disk);
        let out = s.build(true, false).unwrap();
        assert!(out.built, "{name}: {:#?}", out.diagnostics);
        let after = the_mod(&disk);
        // The build added files: the component and its summary at the least.
        let added: Vec<&String> = after.keys().filter(|p| !before.contains_key(*p)).collect();
        assert!(added.len() >= 2, "{name}: {added:?}");
        if name == "patina-coin" {
            assert!(
                added.contains(&&"mod/data/amount_kinds/coins.ron".to_string()),
                "{added:?}"
            );
        }

        // The folder as the build left it, on the real disk, with a temporary file
        // a write that was cut short would leave.
        let folder = Scratch::new(name);
        for (path, bytes) in &after {
            let to = folder.0.join(path.strip_prefix("mod/").unwrap());
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::write(to, bytes).unwrap();
        }
        let component = folder.0.join(&s.m.wasm);
        assert!(component.exists(), "{name}: {component:?}");
        std::fs::write(patina_manifold::package::temp_path(&component), b"\0as").unwrap();

        // Copied as the tests copy a mod: nothing the build added is there. The
        // ledger is a source the build keeps, so it is there as the build left it.
        let again = MemDisk::new();
        copy_dir(&again, &folder.0, &folder.0, "mod");
        let again = the_mod(&again);
        assert_eq!(
            again.keys().collect::<Vec<_>>(),
            before.keys().collect::<Vec<_>>(),
            "{name}"
        );
        for (path, bytes) in &again {
            let want = if path == "mod/.patina/shapes.txt" {
                &after[path]
            } else {
                &before[path]
            };
            assert!(bytes == want, "{name}: {path} differs");
        }
    }
}
