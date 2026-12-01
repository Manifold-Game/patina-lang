//! Review finding R5: the shape ledger (`.patina/shapes.txt`) is the only record of a
//! mod's persist versions, so the driver does not guess around a ledger it cannot
//! read: a line that is no row stops the build, and a ledger missing beside a
//! component that carries a release's versions is said.
//!
//! D09: the ledger records releases, and only `patina publish` writes it
//! (`publish_driver.rs`). A build reads it: a part whose shape no release had is a
//! draft of the next version, the same draft through a session's saves, so an
//! upgrade is typed by the release.

mod review_driver_support;

use patina::disk::Refuse;
use review_driver_support::{backend, declared, edit, koth_with, open, session, snapshot};

const LEDGER: &str = "mod/.patina/shapes.txt";
const COUNTER: &str = "mod/patina_counter.component.wasm";
const KOTH: &str = "mod/patina_koth.component.wasm";
const KOTH_LEDGER: &str = LEDGER;

#[test]
fn r5_a_ledger_left_with_merge_markers_stops_the_build() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-counter", &[]);
    edit(
        &disk,
        "mod/scripts/counter.pta",
        "    sync var clicks = 0\n",
        "    sync var clicks = 0\n    sync var best = 0\n",
    );
    disk.put(
        LEDGER,
        "counter 1 \n<<<<<<< HEAD\ncounter--public 1 clicks:int\ncounter--public 2 clicks:int,top:int\n=======\ncounter--public 1 clicks:int\n>>>>>>> theirs\n",
    );
    let before = snapshot(&disk);
    let e = s.build(true, false).err().expect("the build stops");
    assert_eq!(
        e,
        "mod/.patina/shapes.txt:2: `<<<<<<< HEAD` is not a row of the shape ledger (`part version shape kinds`): the file holds this mod's persist versions, so fix it by hand or restore it"
    );
    assert!(snapshot(&disk) == before, "nothing written");
}

#[test]
fn r5_one_version_with_two_shapes_stops_the_build() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-counter", &[]);
    // A merge taken without its markers: both sides' version 2.
    disk.put(
        LEDGER,
        "counter 1 \ncounter--public 1 clicks:int\ncounter--public 2 clicks:int,top:int\ncounter--public 2 clicks:int,best:int\n",
    );
    let e = s.build(true, false).err().expect("the build stops");
    assert_eq!(
        e,
        "mod/.patina/shapes.txt:4: version 2 of `counter--public` is recorded twice, as `clicks:int,top:int` (line 3) and as `clicks:int,best:int`: two saved shapes cannot share a version, so give one of them the next version by hand"
    );
    // The same row twice is one row.
    disk.put(
        LEDGER,
        "counter 1 \ncounter--public 1 clicks:int\ncounter--public 1 clicks:int\n",
    );
    assert!(s.build(true, false).unwrap().built);
    assert_eq!(declared(&disk, COUNTER, "counter--public"), (1, false));
}

#[test]
fn r5_a_ledger_that_cannot_be_read_stops_the_build() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-counter", &[]);
    assert!(s.build(true, false).unwrap().built);
    disk.refuse(LEDGER, Refuse::Read, 1);
    edit(
        &disk,
        "mod/scripts/counter.pta",
        "    sync var clicks = 0\n",
        "    sync var clicks = 0\n    sync var best = 0\n",
    );
    let before = snapshot(&disk);
    let e = s.build(true, false).err().expect("the build stops");
    assert!(e.starts_with("mod/.patina/shapes.txt: "), "{e}");
    assert!(
        snapshot(&disk) == before,
        "nothing written at version 1 again"
    );
    // Readable again: the save is a draft of the next version.
    assert!(s.build(true, false).unwrap().built);
    assert_eq!(declared(&disk, COUNTER, "counter--public"), (2, true));
}

#[test]
fn r5_the_next_version_is_one_past_the_highest() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-counter", &[]);
    // A version was skipped (a write that failed after the ledger was written).
    disk.put(
        LEDGER,
        "counter 1 \ncounter--public 1 clicks:int\ncounter--public 3 clicks:int,top:int\n",
    );
    let before = disk.get(LEDGER).unwrap();
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    assert_eq!(declared(&disk, COUNTER, "counter--public"), (4, true));
    assert_eq!(
        disk.get(LEDGER).unwrap(),
        before,
        "a build writes no ledger"
    );
    // Rows out of order are not put in order by guessing.
    disk.put(
        LEDGER,
        "counter 1 \ncounter--public 2 clicks:int,top:int\ncounter--public 1 clicks:int\n",
    );
    let e = s.build(true, false).err().expect("the build stops");
    assert!(
        e.starts_with(
            "mod/.patina/shapes.txt:3: version 1 of `counter--public` comes after version 2"
        ),
        "{e}"
    );
}

#[test]
fn r5_a_ledger_missing_beside_a_built_component_is_said() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-counter", &[]);
    let out = s.build(true, false).unwrap();
    assert!(out.notes.is_empty(), "{:?}", out.notes);
    edit(
        &disk,
        "mod/scripts/counter.pta",
        "    sync var clicks = 0\n",
        "    sync var clicks = 0\n    sync var best = 0\n",
    );
    assert!(s.build(true, false).unwrap().built);
    assert_eq!(declared(&disk, COUNTER, "counter--public"), (2, true));
    // The folder `.patina` is deleted; the component it described is still there.
    disk.remove(LEDGER);
    let out = s.build(true, false).unwrap();
    assert!(out.built);
    assert_eq!(
        out.notes,
        [
            "patina: warning: mod/.patina/shapes.txt is missing, but mod/patina_counter.component.wasm was built before: persist versions start again at 1, and a game or a saved world that has the earlier build's will refuse this one. Restore the file if you can (it belongs in version control)"
        ]
    );
    // A mod never built has no ledger and nothing to say.
    let (disk, mut s) = open(&backend, "patina-counter", &[]);
    disk.remove(LEDGER);
    let out = s.build(true, false).unwrap();
    assert!(out.built && out.notes.is_empty(), "{:?}", out.notes);
    assert!(disk.get(LEDGER).is_none(), "a build writes no ledger");
    // Its parts are drafts of 1.
    assert_eq!(declared(&disk, COUNTER, "counter--public"), (1, true));
}

/// Play kit finding 6: a mod that was never published has no ledger, and no build
/// writes one (D09). Its component's parts are all drafts of 1, which a build
/// without a ledger declares again, so building it a second time (a `patina build`
/// run twice, a watch's first build) has nothing to warn of. A component with a
/// draft past 1 had a release before it, and is still said.
#[test]
fn r5_a_never_published_mod_builds_again_without_a_warning() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-counter", &[]);
    disk.remove(LEDGER);
    let out = s.build(true, false).unwrap();
    assert!(out.built && out.notes.is_empty(), "{:?}", out.notes);
    assert_eq!(declared(&disk, COUNTER, "counter--public"), (1, true));
    // A second `patina build`: a session of its own, over the component the first
    // wrote.
    let mut again = session(&disk, &backend, &[]);
    let out = again.build(true, false).unwrap();
    assert!(out.built && out.notes.is_empty(), "{:?}", out.notes);
    // A save in the same session.
    edit(
        &disk,
        "mod/scripts/counter.pta",
        "    sync var clicks = 0
",
        "    sync var clicks = 0
    sync var best = 0
",
    );
    let out = again.build(true, false).unwrap();
    assert!(out.built && out.notes.is_empty(), "{:?}", out.notes);
    assert!(disk.get(LEDGER).is_none(), "a build writes no ledger");

    // Every part a draft of 2: a release recorded the 1s, so a ledger gone now
    // would number them 1 again, and that is said.
    let (disk, mut s) = open(&backend, "patina-counter", &[]);
    disk.put(
        LEDGER,
        "counter 1 old:int
counter--public 1 old:int
",
    );
    assert!(s.build(true, false).unwrap().built);
    assert_eq!(declared(&disk, COUNTER, "counter"), (2, true));
    assert_eq!(declared(&disk, COUNTER, "counter--public"), (2, true));
    disk.remove(LEDGER);
    let out = session(&disk, &backend, &[]).build(true, false).unwrap();
    assert!(out.built);
    assert_eq!(
        out.notes,
        [
            "patina: warning: mod/.patina/shapes.txt is missing, but mod/patina_counter.component.wasm was built before: persist versions start again at 1, and a game or a saved world that has the earlier build's will refuse this one. Restore the file if you can (it belongs in version control)"
        ]
    );
}

/// D09, the review's sequence (`reload.md` 7): a var's type changes with an upgrade
/// that converts it, then an unrelated var is added. When every save was a version,
/// the second typed `old.time_left` by the first (`int`), and the untouched upgrade
/// failed P0304. Both saves are one draft of version 2 now: `old` is the release's,
/// a `time?`, and the ledger is as it was.
#[test]
fn d09_an_upgrade_is_typed_by_the_release_through_a_sessions_saves() {
    let Some(backend) = backend() else { return };
    // On the base packs it builds on (ladder-on-base 2).
    let koth = koth_with();
    let with: Vec<&str> = koth.iter().map(String::as_str).collect();
    let (disk, mut s) = open(&backend, "patina-koth", &with);
    let ledger = disk.get(KOTH_LEDGER).expect("the mod's ledger");
    let file = "mod/scripts/king_of_the_hill.pta";
    edit(
        &disk,
        file,
        "    sync var time_left = 0s\n",
        "    sync var time_left = 0\n\n    upgrade(old) { if let t = old.time_left { time_left = round(t / 1s) } }\n",
    );
    edit(
        &disk,
        file,
        "        time_left = round_length\n",
        "        time_left = round(round_length / 1s)\n",
    );
    edit(
        &disk,
        file,
        "            time_left -= 1s\n",
        "            time_left -= 1\n",
    );
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    assert_eq!(declared(&disk, KOTH, "king_of_the_hill--public"), (2, true));
    // An unrelated var; the upgrade is untouched.
    edit(
        &disk,
        file,
        "    sync var time_left = 0\n",
        "    sync var time_left = 0\n    sync var round_no = 0\n",
    );
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    assert_eq!(declared(&disk, KOTH, "king_of_the_hill--public"), (2, true));
    assert_eq!(
        disk.get(KOTH_LEDGER).unwrap(),
        ledger,
        "a build writes no ledger"
    );
}
