//! Review finding R8: what `patina build` compares a save with is the build the
//! folder's component is, read from the component itself, not every part the ledger
//! ever recorded. Each build here is a fresh session, as each run of `patina build`
//! is.

mod review_driver_support;

use std::rc::Rc;
use std::sync::Arc;

use patina::disk::MemDisk;
use patina::driver::Outcome;
use patina_db::ReloadShape;
use patina_db::reload::Live;
use patina_manifold::Backend;
use review_driver_support::{backend, copy_mod, edit, session, withs};

/// One run of `patina build` on the folder.
fn build(disk: &Rc<MemDisk>, backend: &Arc<Backend>, with: &[&str]) -> Outcome {
    let mut s = session(disk, backend, &withs(with));
    let out = s.build(true, false).expect("the build runs");
    assert!(out.built, "{:#?}", out.diagnostics);
    out
}

/// The reload check's warnings: (code, message).
fn said(out: &Outcome) -> Vec<(&'static str, String)> {
    out.raw
        .iter()
        .filter(|d| d.code.starts_with("P097"))
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

fn counter(backend: &Arc<Backend>) -> Rc<MemDisk> {
    let disk = Rc::new(MemDisk::new());
    copy_mod(&disk, "patina-counter", "mod");
    // Without its HUD, which binds the synced var these tests move about.
    for p in disk.paths() {
        if p.starts_with("mod/assets/ui/") {
            disk.remove(&p);
        }
    }
    assert_eq!(said(&build(&disk, backend, &[])), []);
    disk
}

const COUNTER: &str = "mod/scripts/counter.pta";

/// What the engine's development reload takes live, beyond code: an edit it takes is
/// no restart (`reload_adds_components`, `reload_reapproves_uses`).
fn live(backend: &Arc<Backend>) -> Live {
    Live::of(&backend.bundle.description.features)
}

/// `restart` said once, unless the engine takes the edit live (`taken`): then
/// nothing.
fn restart_unless(taken: bool, restart: &str) -> Vec<(&'static str, String)> {
    match taken {
        true => vec![],
        false => vec![("P0970", restart.to_string())],
    }
}

#[test]
fn r8_a_part_that_went_away_is_said_once_and_comes_back_as_new() {
    let Some(backend) = backend() else { return };
    let disk = counter(&backend);
    edit(
        &disk,
        COUNTER,
        "    sync var clicks = 0",
        "    var clicks = 0",
    );
    assert_eq!(
        said(&build(&disk, &backend, &[])),
        [(
            "P0971",
            "`clicks` moves to another audience, so every copy starts it again at its starting value".into()
        )]
    );
    // Nothing edited, then a body: the game has that build, and loses nothing more.
    assert_eq!(said(&build(&disk, &backend, &[])), []);
    edit(&disk, COUNTER, "\"Ten more!\"", "\"Ten more.\"");
    assert_eq!(said(&build(&disk, &backend, &[])), []);
    // A synced var again: the part the game no longer has is a new part, which an
    // engine that adds parts live takes without a restart.
    edit(
        &disk,
        COUNTER,
        "    var clicks = 0\n",
        "    var clicks = 0\n    sync var shown = 0\n",
    );
    assert_eq!(
        said(&build(&disk, &backend, &[])),
        restart_unless(
            live(&backend).adds_components,
            "this edit needs a restart: `shown` is `Counter`'s first var for this audience, which adds a part (`counter--public`) to the component"
        )
    );
}

#[test]
fn r8_permissions_and_amounts_are_compared_by_a_one_shot_build() {
    let Some(backend) = backend() else { return };
    let disk = Rc::new(MemDisk::new());
    copy_mod(&disk, "patina-door", "mod");
    copy_mod(&disk, "test-patina", "with/test-patina");
    let with = ["test-patina"];
    assert_eq!(said(&build(&disk, &backend, &with)), []);
    edit(
        &disk,
        "mod/mod.toml",
        "uses = [\"gameplay.presentation\", \"entity.others\"]",
        "uses = [\"gameplay.presentation\"]",
    );
    // An engine that re-approves the uses live takes it without a restart.
    assert_eq!(
        said(&build(&disk, &backend, &with)),
        restart_unless(
            live(&backend).reapproves_uses,
            "this edit needs a restart: the mod's permissions (`[permissions] uses` in mod.toml) changed"
        )
    );
    assert_eq!(said(&build(&disk, &backend, &with)), [], "said once");
    // A new amount type.
    let hinge = "mod/scripts/hinge.pta";
    edit(
        &disk,
        hinge,
        "component Hinge {",
        "pub amount Oil\n\ncomponent Hinge {",
    );
    assert_eq!(
        said(&build(&disk, &backend, &with)),
        [(
            "P0970",
            "this edit needs a restart: `Oil` is a new amount type, whose kind the engine reads at a start".into()
        )]
    );
    // A script deleted: its component and what every entity loses with it.
    disk.remove("mod/scripts/door_log.pta");
    assert_eq!(
        said(&build(&disk, &backend, &with)),
        [(
            "P0972",
            "this save removes the component `DoorLog`: every entity that has one loses it, and its `openings` with it".into()
        )]
    );
    assert_eq!(said(&build(&disk, &backend, &with)), [], "said once");
}

#[test]
fn r8_the_component_carries_the_shape_it_is_compared_by() {
    let Some(backend) = backend() else { return };
    let disk = counter(&backend);
    let component = disk.get("mod/patina_counter.component.wasm").unwrap();
    let shape = ReloadShape::from_component(&component).expect("the section");
    assert_eq!(
        shape.to_text(),
        "patina-reload-shape 2\nuses \namounts \ncomponent counter Counter scripts/counter.pta\npart counter server 1\npart counter--public replicated 1\nfield clicks int I64\n"
    );
    // With no component in the folder nothing runs: nothing is compared, whatever
    // the ledger remembers.
    disk.remove("mod/patina_counter.component.wasm");
    edit(
        &disk,
        COUNTER,
        "    sync var clicks = 0",
        "    var clicks = 0",
    );
    assert_eq!(said(&build(&disk, &backend, &[])), []);
}
