//! Review finding R5: the shape ledger (`.patina/shapes.txt`) is the only record of a
//! mod's persist versions, so the driver does not guess around a ledger it cannot
//! read: a line that is no row stops the build, and a ledger missing beside a
//! component that was built is said.

mod review_driver_support;

use patina::disk::Refuse;
use review_driver_support::{backend, edit, open, snapshot, versions};

const LEDGER: &str = "mod/.patina/shapes.txt";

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
    assert_eq!(versions(&disk.text(LEDGER).unwrap())["counter--public"], 1);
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
    // Readable again: the save is one version on.
    assert!(s.build(true, false).unwrap().built);
    assert_eq!(versions(&disk.text(LEDGER).unwrap())["counter--public"], 2);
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
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    let ledger = disk.text(LEDGER).unwrap();
    assert_eq!(versions(&ledger)["counter--public"], 4, "{ledger}");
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
    assert_eq!(versions(&disk.text(LEDGER).unwrap())["counter--public"], 2);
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
    assert!(
        disk.text(LEDGER).unwrap().starts_with("# "),
        "the file says what it is"
    );
}
