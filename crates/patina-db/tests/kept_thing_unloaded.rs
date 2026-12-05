//! A kept thing whose offering component is no longer there (docs/decisions.md, "A
//! thing is kept"): its offer is a type id no loaded component has, but its entity
//! is still found, so it reads as kept (`if let` takes it), and a call on it fails
//! the run at the call. A trait only this mod names fails in this mod's words; a
//! trait other mods offer asks the engine, whose `missing` answer fails it in the
//! engine's case's words. The engine side, a save loaded without the offering mod,
//! is `e2e/manifold/tests/kept_unloaded.rs`. Fails without an engine.

mod review_backend_support;

use std::sync::Arc;

use patina_db::Db;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// A watch keeping a thing of `trait_` (written `pub` or not); `use` reads it and,
/// when `call`, calls it.
fn watch(public: bool, call: bool) -> String {
    let p = if public { "pub " } else { "" };
    let then = if call { "seen = k.heat()" } else { "seen = 1" };
    format!(
        "{p}trait Hot {{
    fn heat() -> int
}}

component Stove: Hot {{
    {p}fn heat() -> int {{
        return 3
    }}
}}

component Watch {{
    var kept: Hot? = none
    var seen = 0

    on use(by) {{
        if let k = kept {{
            {then}
        }} else {{
            seen = 2
        }}
        kept = kept
    }}
}}
"
    )
}

/// An offer no component of this build has: the type id of a component of a mod
/// that is no longer loaded.
const GONE_OFFER: u64 = 77;

/// The kept thing as the engine holds it: there, an entity's, of [`GONE_OFFER`],
/// whose lasting id is 1001; then `seen`.
fn kept() -> Vec<u8> {
    Bytes::default()
        .byte(1)
        .uint(0)
        .uint(GONE_OFFER)
        .uint(11)
        .uint(1001)
        .int(0)
        .done()
}

/// A host on which the kept thing's entity is found again (handle 111).
fn host() -> Scripted {
    let mut h = Scripted::new();
    h.server = true;
    h.parts.insert((4, part("watch")), kept());
    h.on("manifold:entity/entity#resolve-id", move |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, 111);
        Ok(vec![])
    });
    h.on("manifold:world/world-time#tick", |_, _| {
        Ok(vec![patina_interp::Val::I64(100)])
    });
    h
}

/// Whether the watch's `seen` is still 0: nothing of the failed run was kept.
fn unseen(h: &Scripted) -> bool {
    h.parts[&(4, part("watch"))].ends_with(&Bytes::default().int(0).done())
}

/// Its offerer gone, the thing still reads as kept: its entity is there.
#[test]
fn a_thing_whose_offerer_is_gone_reads_as_kept() {
    let Some(backend) = backend() else { return };
    for public in [false, true] {
        let linked = linked(build(&backend, &[("watch.pta", &watch(public, false))]));
        let mut run = Run::new(&linked, host());
        run.dispatch("Watch", "use", (4, 40), (5, 50)).unwrap();
        let after = run.host().parts[&(4, part("watch"))].clone();
        assert!(
            after.ends_with(&Bytes::default().int(1).done()),
            "kept, `pub` {public}: {after:?}"
        );
    }
}

/// A call on it, through a trait only this mod names, fails at the call: nothing
/// in this mod offers the trait for that thing, and nothing of the run is kept.
#[test]
fn a_call_on_it_through_the_mods_own_trait_fails_at_the_call() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("watch.pta", &watch(false, true))]));
    let mut run = Run::new(&linked, host());
    let out = run.dispatch("Watch", "use", (4, 40), (5, 50));
    assert!(out.is_err(), "the run fails: {out:?}");
    let why = run.host().failing.last().expect("a reason").clone();
    assert!(
        why.contains("nothing in this mod offers `Hot` for this thing"),
        "{why}"
    );
    assert!(unseen(run.host()));
}

/// Through a trait other mods offer, the call asks the engine, which answers that
/// nothing on the entity offers it any more (`missing`): the run fails at the call
/// in those words.
#[test]
fn a_call_on_it_through_a_pub_trait_fails_as_the_engine_answers() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("watch.pta", &watch(true, true))]));
    let mut h = host();
    // call-error::missing.
    h.on("manifold:interop/calls#call", |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 1);
        cx.u8(rp + 4, 1);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    let out = run.dispatch("Watch", "use", (4, 40), (5, 50));
    assert!(out.is_err(), "the run fails: {out:?}");
    assert_eq!(
        run.host().failing,
        ["a call through a trait: the thing is gone, or no longer offers it"]
    );
    assert!(unseen(run.host()));
}

const HEATER: &str = include_str!("../../../e2e/manifold/tests/kept_unloaded/heater.pta");
const COAL: &str = include_str!("../../../e2e/manifold/tests/kept_unloaded/coal.pta");
const KEEPER: &str = include_str!("../../../e2e/manifold/tests/kept_unloaded/keeper.pta");

/// Mod `id` built from `script` against `deps`: its errors, and its surface.
fn built(
    backend: &Arc<patina_manifold::Backend>,
    id: &str,
    script: &str,
    deps: Vec<patina_sema::Interface>,
) -> (Vec<String>, patina_sema::Interface) {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file("scripts/main.pta", script.to_string());
    db.set_interfaces(deps);
    let b = db.build(id, &Default::default());
    let errors = b
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| format!("{}: {}", d.code, d.message))
        .collect();
    (errors, db.interface(id))
}

/// The scripts of the end-to-end test (`e2e/manifold/tests/kept_unloaded.rs`) build:
/// the contract's trait, the offerer that goes away, and the keeper.
#[test]
fn the_end_to_end_mods_build() {
    let Some(backend) = backend() else { return };
    let (errors, heater) = built(&backend, "patina-kept-heater", HEATER, vec![]);
    assert_eq!(errors, Vec::<String>::new());
    let (errors, _) = built(&backend, "patina-kept-coal", COAL, vec![heater.clone()]);
    assert_eq!(errors, Vec::<String>::new());
    let (errors, _) = built(&backend, "patina-kept-keeper", KEEPER, vec![heater]);
    assert_eq!(errors, Vec::<String>::new());
}
