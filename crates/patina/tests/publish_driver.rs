//! Rung 15, stage 1: what `patina publish` does, through the library, with the engine's
//! packer stood in for (`patina::publish::Packer`): the packer is asked its SDK before
//! anything is built, and one of another SDK or one that can't be run is refused; the
//! mod is built to ship and written as `build --ship` writes it; the packer is handed
//! that component and the mod's `mod.toml`, and its archive is the publish's; a build
//! that does not compile is handed to no packer; a packer that refuses, or says it
//! packed and wrote nothing, publishes nothing. The real packer's process form is
//! checked against a stand-in script (Unix).

mod review_driver_support;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use patina::disk::{Disk, MemDisk};
use patina::publish::{self, Packer};
use patina_manifold::Backend;
use review_driver_support::{backend, edit, open, snapshot};

const GATE: &str = "cargo-mod: parity PASS — 2 cases (0 server, 0 client)";

/// A packer that packs into the disk in memory: its archive is `packed:` and the
/// component it was handed.
struct FakePacker {
    disk: Rc<MemDisk>,
    sdk: Result<String, String>,
    /// Refuse with these lines, writing nothing.
    refuse: Option<Vec<String>>,
    /// Write the archive when it packs (one that says it packed and wrote nothing:
    /// false).
    write: bool,
    /// Each publish asked of it: the manifest, the component and its bytes then.
    asked: RefCell<Vec<(PathBuf, PathBuf, Vec<u8>)>>,
    /// The dependency folders each publish was handed.
    deps: RefCell<Vec<Vec<PathBuf>>>,
}

impl FakePacker {
    fn new(disk: &Rc<MemDisk>, backend: &Backend) -> Self {
        FakePacker {
            disk: Rc::clone(disk),
            sdk: Ok(publish::track_of(&backend.resolved.version).unwrap()),
            refuse: None,
            write: true,
            asked: RefCell::new(Vec::new()),
            deps: RefCell::new(Vec::new()),
        }
    }
}

impl Packer for FakePacker {
    fn sdk(&self) -> Result<String, String> {
        self.sdk.clone()
    }

    fn publish(
        &self,
        manifest: &Path,
        component: &Path,
        deps: &[PathBuf],
    ) -> Result<Vec<String>, Vec<String>> {
        self.deps.borrow_mut().push(deps.to_vec());
        let bytes = self
            .disk
            .get(component)
            .expect("the component is written before it is packed");
        self.asked.borrow_mut().push((
            manifest.to_path_buf(),
            component.to_path_buf(),
            bytes.clone(),
        ));
        if let Some(lines) = &self.refuse {
            return Err(lines.clone());
        }
        if self.write {
            let id = "patina-frost";
            let archive = manifest.parent().unwrap().join(format!("{id}.mod"));
            self.disk
                .write(&archive, &[b"packed:".as_slice(), &bytes].concat())
                .unwrap();
        }
        Ok(vec![GATE.to_string()])
    }

    fn name(&self) -> String {
        "fake-cargo-mod".to_string()
    }
}

#[test]
fn a_publish_builds_to_ship_and_its_archive_is_the_packers() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-frost", &["base-standins"]);
    disk.remove("mod/.patina/shapes.txt");
    let packer = FakePacker::new(&disk, &backend);
    let p = s.publish(&packer).unwrap();
    assert!(p.build.built, "{:#?}", p.build.diagnostics);
    // The package as `build --ship` writes it, then the packer's archive.
    assert_eq!(
        disk.take_written(),
        [
            "mod/.patina/shapes.txt",
            "mod/contract.toml",
            "mod/patina_frost.component.wasm",
            "mod/patina-frost.mod"
        ]
    );
    let asked = packer.asked.borrow();
    assert_eq!(asked.len(), 1);
    let (manifest, component, bytes) = &asked[0];
    assert_eq!(manifest, Path::new("mod/mod.toml"));
    assert_eq!(component, Path::new("mod/patina_frost.component.wasm"));
    // Handed the mods it was built with, for its parity gate's stage.
    assert_eq!(
        *packer.deps.borrow(),
        [vec![PathBuf::from("with/base-standins")]]
    );
    // Handed the component as it is shipped: without its names.
    assert_eq!(
        &patina_manifold::ship::without_names(bytes).unwrap(),
        bytes,
        "the packer was handed a component with its names"
    );
    assert_eq!(p.build.component.as_ref(), Some(bytes));
    assert_eq!(
        disk.get("mod/patina-frost.mod").unwrap(),
        [b"packed:".as_slice(), bytes].concat()
    );
    assert_eq!(
        p.archive.as_deref(),
        Some(Path::new("mod/patina-frost.mod"))
    );
    assert_eq!(p.packer, [GATE]);
    assert!(
        p.summary
            .starts_with("patina: published patina-frost -> mod/patina-frost.mod ("),
        "{}",
        p.summary
    );
    // The session builds with names again after it.
    assert!(!s.ship);
    let named = s.build(true, false).unwrap();
    assert_ne!(named.component.as_ref(), Some(bytes));
}

#[test]
fn a_build_that_does_not_compile_is_handed_to_no_packer() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-frost", &["base-standins"]);
    edit(
        &disk,
        "mod/scripts/frost_staff.pta",
        "casts += 1",
        "casts += one",
    );
    let before = snapshot(&disk);
    let packer = FakePacker::new(&disk, &backend);
    let p = s.publish(&packer).unwrap();
    assert!(!p.build.built);
    assert!(p.build.errors() > 0);
    assert!(packer.asked.borrow().is_empty());
    assert_eq!(p.archive, None);
    assert_eq!(
        p.summary,
        "patina: patina-frost does not compile; nothing published"
    );
    assert!(snapshot(&disk) == before, "nothing written");
}

#[test]
fn a_packer_that_refuses_publishes_nothing_and_says_why() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-frost", &["base-standins"]);
    let mut packer = FakePacker::new(&disk, &backend);
    let why = vec![
        "cargo-mod: proving Wasmtime/jco parity in Chromium...".to_string(),
        "Error: Wasmtime/jco parity mismatch in case 1".to_string(),
    ];
    packer.refuse = Some(why.clone());
    let p = s.publish(&packer).unwrap();
    assert!(p.build.built);
    assert_eq!(packer.asked.borrow().len(), 1);
    assert_eq!(p.archive, None);
    assert_eq!(p.packer, why);
    assert_eq!(
        p.summary,
        "patina: the engine's packer refused patina-frost; nothing published"
    );
    assert_eq!(disk.get("mod/patina-frost.mod"), None);

    // A packer that says it packed and wrote no archive: nothing published either.
    packer.refuse = None;
    packer.write = false;
    let p = s.publish(&packer).unwrap();
    assert_eq!(p.archive, None);
    assert_eq!(
        p.summary,
        "patina: the engine's packer said it published patina-frost, but did not write mod/patina-frost.mod; nothing published"
    );
    // Nor is an archive an earlier publish wrote taken for this one's.
    disk.put("mod/patina-frost.mod", b"an earlier publish");
    let p = s.publish(&packer).unwrap();
    assert_eq!(p.archive, None);
    assert_eq!(
        disk.get("mod/patina-frost.mod").unwrap(),
        b"an earlier publish"
    );
}

#[test]
fn a_packer_of_another_sdk_or_none_is_refused_before_anything_is_built() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-frost", &["base-standins"]);
    let before = snapshot(&disk);
    let want = publish::track_of(&backend.resolved.version).unwrap();

    let mut packer = FakePacker::new(&disk, &backend);
    packer.sdk = Ok("0.1".to_string());
    let e = s.publish(&packer).err().expect("refused");
    assert_eq!(
        e,
        format!(
            "fake-cargo-mod packs for SDK 0.1, but the host bundle is SDK {want}: install the cargo-mod of the engine the mod is built against, or name one with --cargo-mod <path>"
        )
    );

    packer.sdk = Err("fake-cargo-mod could not be run: No such file or directory".to_string());
    let e = s.publish(&packer).err().expect("refused");
    assert_eq!(
        e,
        format!(
            "publishing needs the engine's packer, cargo-mod, for SDK {want}, and fake-cargo-mod could not be run: No such file or directory. Install the cargo-mod of the engine the mod is built against, or name one with --cargo-mod <path>"
        )
    );
    assert!(packer.asked.borrow().is_empty());
    assert!(disk.take_written().is_empty());
    assert!(snapshot(&disk) == before, "nothing written");
}

/// The real packer's process form, against a stand-in script: `cargo-mod mod
/// --version` gives its SDK, `cargo-mod mod publish --manifest … --component …` is what
/// it is asked, its own lines are kept when it packs and every line when it refuses.
#[cfg(unix)]
#[test]
fn the_packers_process_is_asked_as_cargo_runs_it() {
    use patina::publish::CargoMod;
    use std::os::unix::fs::PermissionsExt;
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("publish-driver-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let script = |name: &str, publish_exit: u8| {
        let path = dir.join(name);
        std::fs::write(
            &path,
            format!(
                "#!/bin/sh\necho \"$@\" >> \"$0.argv\"\ncase \"$2\" in\n  --version) echo 'cargo-mod 0.2.0 (SDK 0.2, engine 583b1dac54ab)' ;;\n  publish) echo 'npm notice run npx'; echo 'cargo-mod: parity PASS — 3 cases (0 server, 1 client)'; echo 'a line on stderr' >&2; exit {publish_exit} ;;\nesac\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    let packs = CargoMod::at(script("packs", 0));
    let refuses = CargoMod::at(script("refuses", 1));
    let allowing = CargoMod {
        allow_uncompared: true,
        ..CargoMod::at(script("allows", 0))
    };

    assert_eq!(packs.sdk().as_deref(), Ok("0.2"));
    assert_eq!(
        packs.publish(Path::new("m/mod.toml"), Path::new("m/c.wasm"), &[]),
        Ok(vec![
            "cargo-mod: parity PASS — 3 cases (0 server, 1 client)".to_string()
        ])
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("packs.argv")).unwrap(),
        "mod --version\nmod publish --manifest m/mod.toml --component m/c.wasm\n"
    );
    allowing
        .publish(
            Path::new("m/mod.toml"),
            Path::new("m/c.wasm"),
            &[PathBuf::from("d/one"), PathBuf::from("d/two")],
        )
        .unwrap();
    // The allowance is the packer's own flag; each dependency folder a `--dep`.
    assert_eq!(
        std::fs::read_to_string(dir.join("allows.argv")).unwrap(),
        "mod publish --manifest m/mod.toml --component m/c.wasm --allow-uncompared --dep d/one --dep d/two\n"
    );
    assert_eq!(
        refuses.publish(Path::new("m/mod.toml"), Path::new("m/c.wasm"), &[]),
        Err(vec![
            "npm notice run npx".to_string(),
            "cargo-mod: parity PASS — 3 cases (0 server, 1 client)".to_string(),
            "a line on stderr".to_string(),
        ])
    );
    let missing = CargoMod::at(dir.join("no-such-cargo-mod"));
    let e = missing.sdk().unwrap_err();
    assert!(
        e.starts_with(&format!("{} could not be run: ", missing.name())),
        "{e}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
