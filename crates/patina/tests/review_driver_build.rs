//! Review finding T5: what `patina build` and `patina check` do, tested through the
//! library they are made of, on a disk in memory: the package is written in the
//! order the engine's watch needs, a save that does not compile writes nothing, a
//! check writes nothing, `--with` gives the assets of other mods, and the ledgers
//! the test mods carry are the ones a build gives.

mod review_driver_support;

use patina_db::ReloadShape;
use review_driver_support::{
    backend, base_with, declared, edit, frost_with, grapple_with, koth_with, open, snapshot,
    versions,
};

#[test]
fn a_build_writes_the_package_component_last() {
    let Some(backend) = backend() else { return };
    // A mod's first build: every file of the package is written, the component last
    // (a build writes a file only when its bytes differ). The shape ledger is a
    // publish's to write (D09), and a build leaves it alone.
    let (disk, mut s) = open(&backend, "patina-counter", &[]);
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    // The catalog of the mod's text is data the build writes [C11; screens-text-1].
    assert_eq!(
        disk.take_written(),
        [
            "mod/locales/en/patina-text.ftl",
            "mod/contract.toml",
            "mod/patina_counter.component.wasm"
        ]
    );
    assert!(out.summary.starts_with("patina: built patina-counter in "));
    assert!(out.summary.ends_with("patina_counter.component.wasm"));

    // Data the scripts declare goes before the summary.
    let (disk, mut s) = open(&backend, "patina-coin", &["test-patina"]);
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    assert_eq!(
        disk.take_written(),
        [
            "mod/data/amount_kinds/coins.ron",
            "mod/locales/en/patina-text.ftl",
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
    // The mistake fixed: the save is written, a draft of the next version.
    edit(
        &disk,
        "mod/scripts/counter.pta",
        "clicks += one",
        "clicks += 1",
    );
    assert!(s.build(true, false).unwrap().built);
    assert_eq!(
        declared(
            &disk,
            "mod/patina_counter.component.wasm",
            "counter--public"
        ),
        (2, true)
    );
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

/// D09: a test mod's committed ledger is its release, and its code that release: no
/// part the ledger has a row for declares a draft. (A part no release had, as a probe
/// added since, is a draft of 1.)
#[test]
fn the_ledgers_the_test_mods_carry_are_their_code_released() {
    let Some(backend) = backend() else { return };
    let frost = frost_with();
    let grapple = grapple_with();
    let koth = koth_with();
    // The magpie's treasure, follow and flee are the base library's.
    let magpie = base_with(&["base-items", "base-creatures"]);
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
        ("patina-magpie", magpie.iter().map(String::as_str).collect()),
    ] {
        let (disk, mut s) = open(&backend, name, &with);
        let tracked = disk.text("mod/.patina/shapes.txt").unwrap();
        let out = s.build(true, false).unwrap();
        assert!(out.built, "{name}: {:#?}", out.diagnostics);
        let component = s.component_path().to_string_lossy().replace('\\', "/");
        let shape = ReloadShape::from_component(&disk.get(&component).unwrap())
            .expect("the component carries its shape");
        for (part, version) in versions(&tracked) {
            if let Some(p) = shape.parts.get(&part) {
                assert_eq!(
                    (p.version, p.draft),
                    (Some(version), false),
                    "{name}: `{part}` moved since its release; the tracked ledger is stale"
                );
            }
        }
    }
}
