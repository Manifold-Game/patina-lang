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

use patina::disk::{Disk, MemDisk, Refuse};
use patina::publish::{self, Packer};
use patina_db::ReloadShape;
use patina_manifold::Backend;
use review_driver_support::{backend, edit, frost_with, open, root, snapshot};

const LEDGER: &str = "mod/.patina/shapes.txt";
const COMPONENT: &str = "mod/patina_frost.component.wasm";
const ARCHIVE: &str = "mod/patina-frost.mod";
const INTERFACE: &str = "mod/.patina/interface.pta";

/// The version the folder's component declares for `part`, and whether it is a
/// draft.
fn declared(disk: &MemDisk, part: &str) -> (u16, bool) {
    let shape = ReloadShape::from_component(&disk.get(COMPONENT).expect("a component"))
        .expect("the component carries its shape");
    let p = &shape.parts[part];
    (p.version.expect("format 2 gives a version"), p.draft)
}

/// Frost's own `Effects` with a var more: a shape no release has had. The test mod
/// takes base-vitals' Effects across mods (ladder-on-base); these tests are about a
/// mod's own part, so its copy gets the compiler's fixture, which its ledger's
/// released `effects` rows are the shape of.
fn a_var_more(disk: &MemDisk) {
    disk.put(
        "mod/scripts/effects.pta",
        std::fs::read(root().join("crates/patina-db/tests/fixtures/effects.pta")).unwrap(),
    );
    edit(
        disk,
        "mod/scripts/effects.pta",
        "    sync var applied = 0\n",
        "    sync var applied = 0\n    sync var lifted = 0\n",
    );
}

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

    fn pack_contract(&self, manifest: &Path) -> Result<Vec<String>, Vec<String>> {
        let text = String::from_utf8(self.disk.get(manifest).expect("its mod.toml")).unwrap();
        let id = text
            .lines()
            .find_map(|l| l.strip_prefix("id = \""))
            .and_then(|r| r.split('"').next())
            .expect("an id")
            .to_string();
        let archive = manifest.parent().unwrap().join(format!("{id}.mod"));
        self.disk.write(&archive, b"packed contract").unwrap();
        Ok(vec!["cargo-mod: packed contract".to_string()])
    }

    fn name(&self) -> String {
        "fake-cargo-mod".to_string()
    }
}

#[test]
fn a_publish_builds_to_ship_and_its_archive_is_the_packers() {
    let Some(backend) = backend() else { return };
    let frost = frost_with();
    let frost: Vec<&str> = frost.iter().map(String::as_str).collect();
    let (disk, mut s) = open(&backend, "patina-frost", &frost);
    disk.remove("mod/.patina/shapes.txt");
    let packer = FakePacker::new(&disk, &backend);
    let p = s.publish(&packer).unwrap();
    assert!(p.build.built, "{:#?}", p.build.diagnostics);
    // The package as `build --ship` writes it, the packer's archive, then the
    // release's rows (D09).
    assert_eq!(
        disk.take_written(),
        [
            "mod/contract.toml",
            "mod/patina_frost.component.wasm",
            "mod/patina-frost.mod",
            "mod/.patina/shapes.txt",
            "mod/.patina/interface.pta"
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
        [frost_with()
            .iter()
            .map(|w| PathBuf::from(format!("with/{w}")))
            .collect::<Vec<_>>()]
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

/// `patina publish --strip-debug` (dec:1790-1791): the release keeps no file names or
/// lines. A plain publish keeps the `manifold.debug` section its errors point with.
#[test]
fn a_publish_with_strip_debug_ships_no_debug_section() {
    let Some(backend) = backend() else { return };
    let find = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).any(|w| w == needle);
    // The frost staff builds on base's packs (ladder-on-base), as the tests above.
    let frost = frost_with();
    let frost: Vec<&str> = frost.iter().map(String::as_str).collect();
    let (disk, mut s) = open(&backend, "patina-frost", &frost);
    disk.remove("mod/.patina/shapes.txt");
    let packer = FakePacker::new(&disk, &backend);
    let p = s.publish(&packer).unwrap();
    assert!(p.build.built, "{:#?}", p.build.diagnostics);
    let kept = packer.asked.borrow()[0].2.clone();
    assert!(find(&kept, b"manifold.debug"), "a release keeps its lines");

    let (disk, mut s) = open(&backend, "patina-frost", &frost);
    disk.remove("mod/.patina/shapes.txt");
    let packer = FakePacker::new(&disk, &backend);
    s.strip_debug = true;
    let p = s.publish(&packer).unwrap();
    assert!(p.build.built, "{:#?}", p.build.diagnostics);
    let stripped = packer.asked.borrow()[0].2.clone();
    assert!(!find(&stripped, b"manifold.debug"), "stripped of its lines");
    assert_eq!(
        patina_manifold::ship::shipped(&kept, Some(patina_manifold::DEBUG_SECTION)).unwrap(),
        stripped,
        "the same release, its debug section gone"
    );
    assert!(p.archive.is_some());
}

#[test]
fn a_build_that_does_not_compile_is_handed_to_no_packer() {
    let Some(backend) = backend() else { return };
    let frost = frost_with();
    let frost: Vec<&str> = frost.iter().map(String::as_str).collect();
    let (disk, mut s) = open(&backend, "patina-frost", &frost);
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
    let frost = frost_with();
    let frost: Vec<&str> = frost.iter().map(String::as_str).collect();
    let (disk, mut s) = open(&backend, "patina-frost", &frost);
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

/// D09: the publish is the release. A development build declares a shape no release
/// had as a draft and writes no ledger; a packer that refuses records nothing; the
/// publish's build declares no draft, and once the archive is written the ledger has
/// the release's row.
#[test]
fn d09_a_publish_records_its_drafts_and_a_refused_one_records_nothing() {
    let Some(backend) = backend() else { return };
    let frost = frost_with();
    let frost: Vec<&str> = frost.iter().map(String::as_str).collect();
    let (disk, mut s) = open(&backend, "patina-frost", &frost);
    let released = disk.get(LEDGER).unwrap();
    a_var_more(&disk);
    assert!(s.build(true, false).unwrap().built);
    assert_eq!(declared(&disk, "effects--public"), (2, true));
    assert_eq!(disk.get(LEDGER).unwrap(), released);

    let mut packer = FakePacker::new(&disk, &backend);
    packer.refuse = Some(vec!["cargo-mod: no".to_string()]);
    let p = s.publish(&packer).unwrap();
    assert_eq!(p.archive, None);
    assert_eq!(
        disk.get(LEDGER).unwrap(),
        released,
        "a refused pack records nothing"
    );

    packer.refuse = None;
    let p = s.publish(&packer).unwrap();
    assert_eq!(
        p.archive.as_deref(),
        Some(Path::new(ARCHIVE)),
        "{}",
        p.summary
    );
    assert_eq!(
        declared(&disk, "effects--public"),
        (2, false),
        "a release declares no draft"
    );
    let ledger = String::from_utf8(disk.get(LEDGER).unwrap()).unwrap();
    assert!(
        ledger.contains("\neffects--public 2 applied:int,lifted:int I64;I64\n"),
        "{ledger}"
    );
    // From here that shape is the release, and the next change a draft of 3.
    assert!(s.build(true, false).unwrap().built);
    assert_eq!(declared(&disk, "effects--public"), (2, false));
    edit(
        &disk,
        "mod/scripts/effects.pta",
        "    sync var lifted = 0\n",
        "    sync var lifted = 0\n    sync var kept = 0\n",
    );
    assert!(s.build(true, false).unwrap().built);
    assert_eq!(declared(&disk, "effects--public"), (3, true));
}

/// X6 (crossmod-1 I): each release's `pub` surface is graded against the last
/// one's, and a version that understates the change is refused before anything
/// is packed. The released surface is kept in `.patina/interface.pta`.
#[test]
fn x6_a_release_whose_version_understates_its_change_is_refused() {
    let Some(backend) = backend() else { return };
    let frost = frost_with();
    let frost: Vec<&str> = frost.iter().map(String::as_str).collect();
    let (disk, mut s) = open(&backend, "patina-frost", &frost);
    disk.put(
        "mod/scripts/tally.pta",
        "pub component Tally {\n    var n = 0\n\n    pub fn count() -> int {\n        return n\n    }\n}\n",
    );
    let packer = FakePacker::new(&disk, &backend);
    let p = s.publish(&packer).unwrap();
    assert!(p.archive.is_some(), "{}", p.summary);
    let kept = String::from_utf8(disk.get(INTERFACE).unwrap()).unwrap();
    assert!(kept.starts_with("// version 0.1.0\n"), "{kept}");
    assert!(kept.contains("pub fn count("), "{kept}");

    // A function a dependent may call made private, at the same version: refused,
    // the surface kept as it was released, and nothing handed to the packer.
    edit(
        &disk,
        "mod/scripts/tally.pta",
        "    pub fn count(",
        "    fn count(",
    );
    let p = s.publish(&packer).unwrap();
    assert_eq!(p.archive, None);
    assert!(
        p.summary.contains("0.1.0 after 0.1.0") && p.summary.contains("count"),
        "{}",
        p.summary
    );
    assert_eq!(packer.asked.borrow().len(), 1, "the packer was not asked");
    assert_eq!(
        String::from_utf8(disk.get(INTERFACE).unwrap()).unwrap(),
        kept
    );

    // Below 1.0 a minor release may break: 0.2.0 publishes, and is what the next
    // is graded against.
    edit(
        &disk,
        "mod/mod.toml",
        "version = \"0.1.0\"",
        "version = \"0.2.0\"",
    );
    let p = s.publish(&packer).unwrap();
    assert!(p.archive.is_some(), "{}", p.summary);
    let kept = String::from_utf8(disk.get(INTERFACE).unwrap()).unwrap();
    assert!(kept.starts_with("// version 0.2.0\n"), "{kept}");
    assert!(!kept.contains("count"), "{kept}");
}

/// Q40: a release's interface says what each `pub fn` reads and changes, on a
/// comment line just above it, and a change to what it says alone grades internal.
/// Q44: below 1.0 an addition needs a new patch version, and the refusal names the
/// least version that says it.
#[test]
fn q40_q44_a_release_says_what_each_fn_reads_and_changes_and_an_addition_is_a_patch() {
    let Some(backend) = backend() else { return };
    let frost = frost_with();
    let frost: Vec<&str> = frost.iter().map(String::as_str).collect();
    let (disk, mut s) = open(&backend, "patina-frost", &frost);
    disk.put(
        "mod/scripts/tally.pta",
        "pub component Tally {
    var n = 0

    pub fn count() -> int {
        return n
    }
}
",
    );
    let packer = FakePacker::new(&disk, &backend);
    let p = s.publish(&packer).unwrap();
    assert!(p.archive.is_some(), "{}", p.summary);
    let kept = String::from_utf8(disk.get(INTERFACE).unwrap()).unwrap();
    assert!(
        kept.contains(
            "    // reads n; changes nothing
    pub fn count() -> int"
        ),
        "{kept}"
    );

    // A function added at the same version: refused, naming the patch it needs.
    edit(
        &disk,
        "mod/scripts/tally.pta",
        "    pub fn count(",
        "    pub fn bump() {
        n += 1
    }

    pub fn count(",
    );
    let p = s.publish(&packer).unwrap();
    assert_eq!(p.archive, None);
    assert!(
        p.summary
            .contains("which needs a new patch version: 0.1.1 at least; nothing published"),
        "{}",
        p.summary
    );
    edit(
        &disk,
        "mod/mod.toml",
        "version = \"0.1.0\"",
        "version = \"0.1.1\"",
    );
    let p = s.publish(&packer).unwrap();
    assert!(p.archive.is_some(), "{}", p.summary);
    let kept = String::from_utf8(disk.get(INTERFACE).unwrap()).unwrap();
    assert!(
        kept.contains(
            "    // reads n; changes n
    pub fn bump()"
        ),
        "{kept}"
    );

    // `bump` comes to change another var too: what its line says changed, and that
    // alone is internal, so a patch publishes.
    edit(
        &disk,
        "mod/scripts/tally.pta",
        "        n += 1
",
        "        n += 1
        m = n
",
    );
    edit(
        &disk,
        "mod/scripts/tally.pta",
        "    var n = 0
",
        "    var n = 0
    var m = 0
",
    );
    edit(
        &disk,
        "mod/mod.toml",
        "version = \"0.1.1\"",
        "version = \"0.1.2\"",
    );
    let p = s.publish(&packer).unwrap();
    assert!(p.archive.is_some(), "{}", p.summary);
    let kept = String::from_utf8(disk.get(INTERFACE).unwrap()).unwrap();
    assert!(
        kept.contains(
            "    // reads n; changes m, n
    pub fn bump()"
        ),
        "{kept}"
    );

    // `count` coming to change something loses `// computes only`, which a dependent
    // may rely on: that breaks, below 1.0 a minor bump.
    edit(
        &disk,
        "mod/scripts/tally.pta",
        "        return n
",
        "        m = 0
        return n
",
    );
    edit(
        &disk,
        "mod/mod.toml",
        "version = \"0.1.2\"",
        "version = \"0.1.3\"",
    );
    let p = s.publish(&packer).unwrap();
    assert_eq!(p.archive, None);
    assert!(
        p.summary
            .contains("which needs a new minor version: 0.2.0 at least; nothing published"),
        "{}",
        p.summary
    );
}

/// D09: a ledger that can't be written takes the archive with it, so no shipped
/// component carries a version the ledger lacks. And a publish whose ledger is
/// missing where a release is known is refused before anything is built (Q9).
#[test]
fn d09_a_ledger_not_written_removes_the_archive_and_a_lost_one_is_refused() {
    let Some(backend) = backend() else { return };
    let frost = frost_with();
    let frost: Vec<&str> = frost.iter().map(String::as_str).collect();
    let (disk, mut s) = open(&backend, "patina-frost", &frost);
    let released = disk.get(LEDGER).unwrap();
    a_var_more(&disk);
    let packer = FakePacker::new(&disk, &backend);
    disk.refuse(LEDGER, Refuse::Write, 1);
    let p = s.publish(&packer).unwrap();
    assert_eq!(p.archive, None);
    assert_eq!(
        p.summary,
        "patina: the shape ledger could not be written (mod/.patina/shapes.txt: Access is denied.), so mod/patina-frost.mod was removed; nothing published"
    );
    assert_eq!(disk.get(ARCHIVE), None);
    assert_eq!(disk.get(LEDGER).unwrap(), released);

    // The ledger lost: the folder's component carries the releases' versions.
    disk.remove(LEDGER);
    let asked = packer.asked.borrow().len();
    let before = snapshot(&disk);
    let e = s.publish(&packer).err().expect("the publish is refused");
    assert_eq!(
        e,
        "mod/.patina/shapes.txt is missing, but mod/patina_frost.component.wasm carries released persist versions: a publish would number the parts again from 1, and a world saved by that release would refuse this one. Restore the file (it belongs in version control); nothing published"
    );
    assert_eq!(packer.asked.borrow().len(), asked, "nothing was packed");
    assert!(snapshot(&disk) == before, "nothing written");
    // An archive says so too.
    disk.remove(COMPONENT);
    disk.put(ARCHIVE, b"an earlier release");
    let e = s.publish(&packer).err().expect("the publish is refused");
    assert!(
        e.contains(" but mod/patina-frost.mod carries released"),
        "{e}"
    );
    // A folder whose component holds drafts only knows no release: it publishes.
    disk.remove(ARCHIVE);
    assert!(s.build(true, false).unwrap().built);
    assert_eq!(declared(&disk, "effects--public"), (1, true));
    let p = s.publish(&packer).unwrap();
    assert!(p.archive.is_some(), "{}", p.summary);
    assert!(disk.get(LEDGER).is_some());
}

/// Q9 with every part a draft: a component whose parts are all drafts of 2 had a
/// release that recorded the 1s, so a publish without its ledger would number them
/// from 1 again, and is refused like one with a released part. (It checked only for
/// a part that isn't a draft, and published.)
#[test]
fn q9_a_component_of_drafts_past_1_without_its_ledger_is_refused() {
    const COUNTER: &str = "mod/patina_counter.component.wasm";
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-counter", &[]);
    disk.put(
        LEDGER,
        "counter 1 old:int
counter--public 1 old:int
",
    );
    assert!(s.build(true, false).unwrap().built);
    assert_eq!(
        review_driver_support::declared(&disk, COUNTER, "counter"),
        (2, true)
    );
    assert_eq!(
        review_driver_support::declared(&disk, COUNTER, "counter--public"),
        (2, true)
    );
    disk.remove(LEDGER);
    let packer = FakePacker::new(&disk, &backend);
    let before = snapshot(&disk);
    let e = s.publish(&packer).err().expect("the publish is refused");
    assert_eq!(
        e,
        "mod/.patina/shapes.txt is missing, but mod/patina_counter.component.wasm carries released persist versions: a publish would number the parts again from 1, and a world saved by that release would refuse this one. Restore the file (it belongs in version control); nothing published"
    );
    assert!(snapshot(&disk) == before, "nothing written");
}

#[test]
fn a_packer_of_another_sdk_or_none_is_refused_before_anything_is_built() {
    let Some(backend) = backend() else { return };
    let frost = frost_with();
    let frost: Vec<&str> = frost.iter().map(String::as_str).collect();
    let (disk, mut s) = open(&backend, "patina-frost", &frost);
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

/// crossmod-1 K, on the engine's E3: a contract mod publishes. It builds no component;
/// its package holds its surface, and the packer packs it as a mod without code.
#[test]
fn a_contract_mod_publishes_its_surface_without_code() {
    let Some(backend) = backend() else { return };
    let disk = std::rc::Rc::new(MemDisk::new());
    disk.put(
        "mod/mod.toml",
        "[package]\nid = \"vocab\"\nname = \"vocab\"\ndisplay_name = \"vocab\"\nversion = \"0.1.0\"\n\
         sdk = \"0.2\"\nside = \"both\"\nkind = \"contract\"\ndata_format = 1\n",
    );
    disk.put(
        "mod/scripts/vocab.pta",
        "pub trait Pokeable {\n    fn poke() acts\n}\n\npub enum Heat { cold, warm }\n",
    );
    let mut s = review_driver_support::session(&disk, &backend, &[]);
    let packer = FakePacker::new(&disk, &backend);
    let p = s.publish(&packer).unwrap();
    assert_eq!(
        p.archive.as_deref(),
        Some(Path::new("mod/vocab.mod")),
        "{}",
        p.summary
    );
    assert!(p.summary.contains("the contract vocab"), "{}", p.summary);
    assert!(
        packer.asked.borrow().is_empty(),
        "no component was handed over"
    );
    assert!(
        disk.get("mod/vocab.component.wasm").is_none(),
        "no component"
    );
    let surface = String::from_utf8(disk.get("mod/interface.pta").unwrap()).unwrap();
    assert!(surface.contains("pub trait Pokeable"), "{surface}");
    let kept = String::from_utf8(disk.get("mod/.patina/interface.pta").unwrap()).unwrap();
    assert!(kept.starts_with("// version 0.1.0\n"), "{kept}");

    // A contract's release is graded as any mod's (X6): a case gone at the same
    // version understates a breaking change, and is refused before anything is packed.
    let packed = disk.get("mod/vocab.mod");
    disk.put(
        "mod/scripts/vocab.pta",
        "pub trait Pokeable {\n    fn poke() acts\n}\n\npub enum Heat { cold }\n",
    );
    let p = s.publish(&packer).unwrap();
    assert_eq!(p.archive, None, "{}", p.summary);
    assert!(
        p.summary.contains("0.1.0 after 0.1.0") && p.summary.contains("warm"),
        "{}",
        p.summary
    );
    assert_eq!(disk.get("mod/vocab.mod"), packed, "nothing was packed");
    assert_eq!(
        String::from_utf8(disk.get("mod/.patina/interface.pta").unwrap()).unwrap(),
        kept,
        "the released surface is kept"
    );
}

/// X6's "public data keys": a release's record lists the keys its own data declares
/// in its namespace, and the next release is graded against them. A key gone at the
/// same version understates a breaking change and is refused; one added is a
/// compatible change. Another namespace's key and what only an archetype carries are
/// no public key of this mod's.
#[test]
fn x6_a_public_data_key_gone_is_graded_breaking() {
    let Some(backend) = backend() else { return };
    let disk = std::rc::Rc::new(MemDisk::new());
    disk.put(
        "mod/mod.toml",
        "[package]\nid = \"vocab\"\nname = \"vocab\"\ndisplay_name = \"vocab\"\nversion = \"0.1.0\"\n\
         sdk = \"0.2\"\nside = \"both\"\nkind = \"contract\"\ndata_format = 1\n",
    );
    disk.put("mod/scripts/vocab.pta", "pub enum Heat { cold, warm }\n");
    disk.put(
        "mod/data/sound_events/chimes.ron",
        "[SoundEvent(id: \"vocab:chime\"), SoundEvent(id: \"vocab:gong\"), SoundEvent(id: \"other:bell\")]\n",
    );
    let mut s = review_driver_support::session(&disk, &backend, &[]);
    let packer = FakePacker::new(&disk, &backend);
    let p = s.publish(&packer).unwrap();
    assert!(p.archive.is_some(), "{}", p.summary);
    let kept = String::from_utf8(disk.get("mod/.patina/interface.pta").unwrap()).unwrap();
    assert!(
        kept.ends_with(
            "// data keys\n// data key sound vocab:chime\n// data key sound vocab:gong\n"
        ),
        "{kept}"
    );
    // The surface dependents compile against lists no keys.
    let surface = String::from_utf8(disk.get("mod/interface.pta").unwrap()).unwrap();
    assert!(!surface.contains("data key"), "{surface}");

    // The same release again is internal.
    let p = s.publish(&packer).unwrap();
    assert!(p.archive.is_some(), "{}", p.summary);

    // A key added at the same version: the interface grew.
    disk.put(
        "mod/data/sound_events/chimes.ron",
        "[SoundEvent(id: \"vocab:chime\"), SoundEvent(id: \"vocab:gong\"), SoundEvent(id: \"vocab:horn\")]\n",
    );
    let p = s.publish(&packer).unwrap();
    assert_eq!(p.archive, None, "{}", p.summary);
    assert!(
        p.summary.contains("grew") && p.summary.contains("vocab:horn"),
        "{}",
        p.summary
    );

    // A key gone at a new patch version: breaking, refused, the record kept.
    disk.put(
        "mod/data/sound_events/chimes.ron",
        "[SoundEvent(id: \"vocab:chime\")]\n",
    );
    edit(
        &disk,
        "mod/mod.toml",
        "version = \"0.1.0\"",
        "version = \"0.1.1\"",
    );
    let p = s.publish(&packer).unwrap();
    assert_eq!(p.archive, None, "{}", p.summary);
    assert!(
        p.summary.contains("breaks dependents")
            && p.summary.contains("`vocab:gong` (sound) is gone"),
        "{}",
        p.summary
    );
    assert_eq!(
        String::from_utf8(disk.get("mod/.patina/interface.pta").unwrap()).unwrap(),
        kept
    );

    // At a new minor version (below 1.0, the breaking one) it publishes.
    edit(
        &disk,
        "mod/mod.toml",
        "version = \"0.1.1\"",
        "version = \"0.2.0\"",
    );
    let p = s.publish(&packer).unwrap();
    assert!(p.archive.is_some(), "{}", p.summary);
    let kept = String::from_utf8(disk.get("mod/.patina/interface.pta").unwrap()).unwrap();
    assert!(
        kept.starts_with("// version 0.2.0\n")
            && kept.ends_with("// data keys\n// data key sound vocab:chime\n"),
        "{kept}"
    );

    // Renamed, keeping the old key as an alias (`was`): compatible, so a new patch
    // version publishes, and the record lists the alias.
    disk.put(
        "mod/data/sound_events/chimes.ron",
        "[SoundEvent(id: \"vocab:bell\", was: [\"vocab:chime\"])]\n",
    );
    edit(
        &disk,
        "mod/mod.toml",
        "version = \"0.2.0\"",
        "version = \"0.2.1\"",
    );
    let p = s.publish(&packer).unwrap();
    assert!(p.archive.is_some(), "{}", p.summary);
    let kept = String::from_utf8(disk.get("mod/.patina/interface.pta").unwrap()).unwrap();
    assert!(
        kept.ends_with("// data keys\n// data key sound vocab:bell was vocab:chime\n"),
        "{kept}"
    );

    // The alias dropped before the next major (here, minor) version: breaking.
    disk.put(
        "mod/data/sound_events/chimes.ron",
        "[SoundEvent(id: \"vocab:bell\")]\n",
    );
    edit(
        &disk,
        "mod/mod.toml",
        "version = \"0.2.1\"",
        "version = \"0.2.2\"",
    );
    let p = s.publish(&packer).unwrap();
    assert_eq!(p.archive, None, "{}", p.summary);
    assert!(
        p.summary
            .contains("no longer keeps its old key `vocab:chime`"),
        "{}",
        p.summary
    );
}
