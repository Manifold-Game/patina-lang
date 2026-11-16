//! Review finding T5: what `patina build` and `patina check` do, tested through the
//! library they are made of, on a disk in memory: the package is written in the
//! order the engine's watch needs, a save that does not compile writes nothing, a
//! check writes nothing, `--with` gives the assets of other mods, and the ledgers
//! the test mods carry are the ones a build gives.

mod review_driver_support;

use review_driver_support::{backend, edit, open, snapshot, versions};

#[test]
fn a_build_writes_the_package_ledger_first_and_component_last() {
    let Some(backend) = backend() else { return };
    // A mod's first build: no ledger yet, so every file of the package is written.
    // (A build writes a file only when its bytes differ, and the ledger the mod
    // carries may already be the one this build gives.)
    let (disk, mut s) = open(&backend, "patina-counter", &[]);
    disk.remove("mod/.patina/shapes.txt");
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    assert_eq!(
        disk.take_written(),
        [
            "mod/.patina/shapes.txt",
            "mod/contract.toml",
            "mod/patina_counter.component.wasm"
        ]
    );
    assert!(out.summary.starts_with("patina: built patina-counter in "));
    assert!(out.summary.ends_with("patina_counter.component.wasm"));

    // Data the scripts declare goes between the ledger and the summary.
    let (disk, mut s) = open(&backend, "patina-coin", &["test-patina"]);
    disk.remove("mod/.patina/shapes.txt");
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    assert_eq!(
        disk.take_written(),
        [
            "mod/.patina/shapes.txt",
            "mod/data/amount_kinds/coins.ron",
            "mod/contract.toml",
            "mod/patina_coin.component.wasm"
        ]
    );
}

#[test]
fn a_save_that_does_not_compile_writes_nothing() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-counter", &[]);
    assert!(s.build(true, false).unwrap().built);
    disk.take_written();
    // A shape change and a mistake in one save: neither the ledger nor the component
    // may move.
    edit(
        &disk,
        "mod/scripts/counter.pta",
        "    sync var clicks = 0\n",
        "    sync var clicks = 0\n    sync var best = 0\n",
    );
    edit(
        &disk,
        "mod/scripts/counter.pta",
        "clicks += 1",
        "clicks += one",
    );
    let before = snapshot(&disk);
    let out = s.build(true, false).unwrap();
    assert!(!out.built);
    assert_eq!(out.errors(), 1, "{:#?}", out.diagnostics);
    assert_eq!(
        out.summary,
        "patina: patina-counter has 1 error(s); nothing written, so the game keeps the last code that compiled"
    );
    assert!(disk.take_written().is_empty());
    assert!(snapshot(&disk) == before, "no file changed");
    // The mistake fixed: the save is written, and the shape change counts once.
    edit(
        &disk,
        "mod/scripts/counter.pta",
        "clicks += one",
        "clicks += 1",
    );
    assert!(s.build(true, false).unwrap().built);
    let ledger = disk.text("mod/.patina/shapes.txt").unwrap();
    assert_eq!(versions(&ledger)["counter--public"], 2, "{ledger}");
}

#[test]
fn a_check_writes_nothing() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-counter", &[]);
    let before = snapshot(&disk);
    let out = s.build(false, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    assert!(!out.summary.contains(" -> "), "{}", out.summary);
    assert!(disk.take_written().is_empty());
    assert!(snapshot(&disk) == before, "no file changed");
}

#[test]
fn with_gives_another_mods_assets() {
    let Some(backend) = backend() else { return };
    let (_, mut alone) = open(&backend, "patina-door", &[]);
    let out = alone.build(false, false).unwrap();
    assert!(!out.built);
    assert!(out.codes().contains(&"P0601"), "{:#?}", out.diagnostics);
    let (_, mut with) = open(&backend, "patina-door", &["test-patina"]);
    let out = with.build(false, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
}

#[test]
fn emit_pir_gives_the_mods_functions_as_text() {
    let Some(backend) = backend() else { return };
    let (_, mut s) = open(&backend, "patina-counter", &[]);
    let pir = s.build(false, true).unwrap().pir.unwrap();
    assert!(pir.contains("Counter.use"), "{pir}");
    assert!(!pir.contains("fn patina."), "only the mod's own functions");
}

#[test]
fn the_ledgers_the_test_mods_carry_are_the_ones_a_build_gives() {
    let Some(backend) = backend() else { return };
    for (name, with) in [
        ("patina-counter", vec![]),
        ("patina-door", vec!["test-patina"]),
        ("patina-coin", vec!["test-patina"]),
        ("patina-koth", vec!["base-standins"]),
        ("patina-frost", vec!["base-standins"]),
        ("patina-grapple", vec!["base-standins"]),
        ("patina-probes", vec!["base-standins"]),
        ("patina-magpie", vec![]),
    ] {
        let (disk, mut s) = open(&backend, name, &with);
        let tracked = disk.text("mod/.patina/shapes.txt").unwrap();
        let out = s.build(true, false).unwrap();
        assert!(out.built, "{name}: {:#?}", out.diagnostics);
        let built = disk.text("mod/.patina/shapes.txt").unwrap();
        assert_eq!(
            versions(&built),
            versions(&tracked),
            "{name}: the tracked ledger is stale\n{built}"
        );
    }
}
