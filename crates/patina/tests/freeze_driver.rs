//! Rung 8 (the freeze spell), the driver: a mod is built against the `pub` surfaces
//! of the mods it lists under `[deps]`, read from their folders (`--with`), and a
//! save of a dependency's script is a change to its build.

mod review_driver_support;

use std::path::PathBuf;
use std::rc::Rc;

use patina::disk::MemDisk;
use review_driver_support::{backend, edit, session};

const FREEZABLE: &str = "// The base library's contract.
pub trait Freezable {
    fn freeze(duration: time) acts
    fn is_frozen() -> bool => false
    event thawed()
}

trait Private { fn hush() acts }
";

const CONVEYOR: &str = "component Conveyor: Freezable {
    sync var frozen = false
    fn freeze(duration: time) acts { frozen = true }
}
";

/// A disk with a library mod `base` (a data pack with a script) at `with/base`, a
/// stranger at `with/other`, and the mod `belt` at `mod`, which lists `deps`.
fn disk(deps: &str) -> Rc<MemDisk> {
    let disk = Rc::new(MemDisk::new());
    disk.put(
        "with/base/mod.toml",
        "[package]\nid = \"base\"\nkind = \"data-pack\"\n",
    );
    disk.put("with/base/scripts/freezable.pta", FREEZABLE);
    disk.put("with/other/mod.toml", "[package]\nid = \"other\"\n");
    disk.put(
        "with/other/scripts/extra.pta",
        "pub trait Burnable { fn burn() acts }\n",
    );
    disk.put(
        "mod/mod.toml",
        format!("[package]\nid = \"belt\"\n\n{deps}\n[runtime]\nmemory = \"scratch\"\n"),
    );
    disk.put("mod/scripts/conveyor.pta", CONVEYOR);
    disk
}

fn withs() -> Vec<PathBuf> {
    vec![PathBuf::from("with/base"), PathBuf::from("with/other")]
}

/// A mod under `[deps]` gives its `pub` surface, and only that; one that is only
/// given with `--with` gives nothing.
#[test]
fn a_dependencys_pub_surface_is_in_scope() {
    let Some(backend) = backend() else { return };
    let disk = disk("[deps]\nbase = \"^0.1\"\n");
    let mut s = session(&disk, &backend, &withs());
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);

    // A trait of the stranger, and one the library keeps to itself: neither exists.
    for (name, line) in [
        ("Burnable", "fn burn() acts { }"),
        ("Private", "fn hush() acts { }"),
    ] {
        disk.put(
            "mod/scripts/conveyor.pta",
            format!("component Odd: {name} {{\n    var n = 0\n    {line}\n}}\n"),
        );
        let out = s.build(true, false).unwrap();
        assert_eq!(out.codes(), ["P0421"], "{name}: {:#?}", out.diagnostics);
        assert_eq!(out.raw[0].message, format!("there is no trait `{name}`"));
    }
    // The stranger made a dependency: its trait is there.
    edit(
        &disk,
        "mod/mod.toml",
        "base = \"^0.1\"\n",
        "base = \"^0.1\"\nother = \"*\"\n",
    );
    disk.put(
        "mod/scripts/conveyor.pta",
        "component Odd: Burnable {\n    var n = 0\n    fn burn() acts { }\n}\n",
    );
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
}

/// Without the `[deps]` line the library is unknown, though its folder is given.
#[test]
fn a_mod_that_is_not_under_deps_is_unknown() {
    let Some(backend) = backend() else { return };
    let disk = disk("");
    let mut s = session(&disk, &backend, &withs());
    let out = s.build(true, false).unwrap();
    assert_eq!(out.codes(), ["P0421"], "{:#?}", out.diagnostics);
    // And naming its type by the mod says which mod is the stranger.
    disk.put(
        "mod/scripts/conveyor.pta",
        "component C {\n    fn f(x: base.Freezable) { }\n}\n",
    );
    let out = s.build(true, false).unwrap();
    assert_eq!(out.codes(), ["P0608"]);
    assert_eq!(out.raw[0].message, "belt doesn't depend on base.");
    // A dependency that is listed but not given is still a mod this one knows:
    // what is said is that it has no such type.
    edit(
        &disk,
        "mod/mod.toml",
        "[runtime]",
        "[deps]\nmissing = \"1\"\n\n[runtime]",
    );
    disk.put(
        "mod/scripts/conveyor.pta",
        "component C {\n    fn f(x: missing.Thing) { }\n}\n",
    );
    let out = s.build(true, false).unwrap();
    assert_eq!(out.codes(), ["P0201"], "{:#?}", out.diagnostics);
    assert_eq!(out.raw[0].message, "there is no type `Thing`");
}

/// A save of a dependency's script is seen as a change to the mod's own build: an
/// edit to a trait it offers is checked at once; an edit that leaves the surface
/// as it was rebuilds to the same component.
#[test]
fn a_save_of_a_dependencys_script_is_a_change_to_the_build() {
    let Some(backend) = backend() else { return };
    let disk = disk("[deps]\nbase = \"^0.1\"\n");
    let mut s = session(&disk, &backend, &withs());
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    assert!(s.look() == *s.record(), "nothing changed yet");
    let component = disk.get("mod/belt.component.wasm").unwrap();

    // The library's trait takes one more value.
    edit(
        &disk,
        "with/base/scripts/freezable.pta",
        "fn freeze(duration: time) acts",
        "fn freeze(duration: time, depth: distance) acts",
    );
    assert!(s.look() != *s.record(), "the watch sees the library's save");
    let out = s.build(true, false).unwrap();
    assert_eq!(out.codes(), ["P0426"], "{:#?}", out.diagnostics);
    assert_eq!(
        out.raw[0].message,
        "`freeze` must be exactly as `Freezable` says: `fn freeze(duration: time, depth: distance) acts`"
    );
    assert_eq!(
        disk.get("mod/belt.component.wasm").unwrap(),
        component,
        "the game keeps the last code that compiled"
    );

    // Back, with a comment more and a private trait changed: the same surface, so
    // the same component (the offers' ids are made of the trait's shape).
    disk.put(
        "with/base/scripts/freezable.pta",
        FREEZABLE
            .replace(
                "// The base library's contract.",
                "// The contract, reworded.",
            )
            .replace(
                "trait Private { fn hush() acts }",
                "trait Private { fn hush(n: int) acts }",
            ),
    );
    assert!(s.look() != *s.record());
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    assert_eq!(disk.get("mod/belt.component.wasm").unwrap(), component);

    // A default's code is part of the surface: the offerer that leaves the
    // function out is built with the new one.
    edit(
        &disk,
        "with/base/scripts/freezable.pta",
        "=> false",
        "=> true",
    );
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    assert_ne!(disk.get("mod/belt.component.wasm").unwrap(), component);
}

/// `patina build --ship`: the component without its names. A fifth smaller, still
/// a component, and still carrying what gives a problem its line
/// (`manifold.debug`) and what a later build compares itself with
/// (`patina:reload-shape`).
#[test]
fn a_shipped_build_has_no_names() {
    let Some(backend) = backend() else { return };
    let sections = |bytes: &[u8]| -> Vec<String> {
        wasmparser::Parser::new(0)
            .parse_all(bytes)
            .filter_map(|p| match p.expect("a valid component") {
                wasmparser::Payload::CustomSection(c) => Some(c.name().to_string()),
                _ => None,
            })
            .collect()
    };
    let disk = disk("[deps]\nbase = \"^0.1\"\n");
    let mut s = session(&disk, &backend, &withs());
    assert!(s.build(true, false).unwrap().built);
    let named = disk.get("mod/belt.component.wasm").unwrap();
    assert!(sections(&named).iter().any(|n| n == "name"));
    assert!(sections(&named).iter().any(|n| n == "component-name"));

    let disk = self::disk("[deps]\nbase = \"^0.1\"\n");
    let mut s = session(&disk, &backend, &withs());
    s.ship = true;
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    let shipped = disk.get("mod/belt.component.wasm").unwrap();
    assert_eq!(out.component.as_deref(), Some(&shipped[..]));
    let kept = sections(&shipped);
    assert!(
        !kept.iter().any(|n| n == "name" || n == "component-name"),
        "{kept:?}"
    );
    for section in ["manifold.debug", "patina:reload-shape"] {
        assert!(kept.iter().any(|n| n == section), "{section}: {kept:?}");
    }
    wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
        .validate_all(&shipped)
        .expect("a shipped component is a valid component");
    assert!(
        shipped.len() * 10 < named.len() * 9,
        "{} of {} bytes",
        shipped.len(),
        named.len()
    );
    // A build over a shipped component still knows what the game runs: a save
    // that removes the component is said.
    disk.put(
        "mod/scripts/conveyor.pta",
        "component Belt {\n    var n = 0\n}\n",
    );
    let out = s.build(true, false).unwrap();
    assert!(
        out.codes().contains(&"P0972"),
        "{:?}: {:#?}",
        out.codes(),
        out.diagnostics
    );
}
