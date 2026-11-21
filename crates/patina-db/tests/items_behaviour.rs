//! items-1: an item kind's behaviour (`item Lantern { … }`, O6). Its vars live on
//! each stack in the mod's item components, which the build writes as data (with
//! the kind's patch that carries them); its handlers hear their stacks' activity
//! through an item scope, and a run reads and writes its stack's state
//! (`amounts.read-state` / `write-state`). Fails without an engine that has them.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const LANTERN: &str = "item Lantern: Carried {
    sync var fuel = 100.0 merge .mean
    var lightings = 0

    on equipped(slot: Slot) {
        lightings += 1
        fuel -= 1.0
    }
    on unequipped {
        fuel -= 0.5
    }
}
";

fn item_engine(backend: &patina_manifold::Backend) -> bool {
    backend.bundle.description.features.get("item_scopes") == Some(&true)
}

// ---- the checker -----------------------------------------------------------------

#[test]
fn what_an_item_may_not_have_is_said_where_it_is_written() {
    let Some(backend) = backend() else { return };
    for (src, code, says) in [
        (
            "item Torch {\n    on every 1s {\n    }\n}\n",
            "P0871",
            "no `on every`",
        ),
        (
            "item Torch {\n    on use(other) {\n    }\n}\n",
            "P0872",
            "its own events",
        ),
        (
            "item Torch {\n    var name = \"x\" merge .mean\n}\n",
            "P0873",
            "merge numbers",
        ),
        (
            "item Torch {\n    var heat = 1 merge .equal\n}\n",
            "P0874",
            "make it `sync var`",
        ),
        (
            "item Torch {\n    var lit = 0 merge .avg\n}\n",
            "P0873",
            "no merge rule",
        ),
        (
            "item Torch {\n    var owner: Entity? = none\n}\n",
            "P0876",
            "can't keep",
        ),
        (
            "item Torch {\n    var heat = 0\n    upgrade(old) {\n    }\n}\n",
            "P0877",
            "`upgrade`",
        ),
        (
            "component Bag {\n    var n = 0 merge .max\n}\n",
            "P0878",
            "an item's vars",
        ),
        (
            "item Torch: Freezable {\n}\n",
            "P0879",
            "no traits",
        ),
        ("pub item Torch {\n}\n", "P0880", "no `pub`"),
        (
            "item Torch {\n    on equipped {\n        entity.despawn()\n    }\n}\n",
            "P0465",
            "`holder`",
        ),
    ] {
        let b = build(&backend, &[("torch.pta", src)]);
        let (got, msg) = first_error(&b);
        assert_eq!(got, code, "{src}: {msg}");
        assert!(msg.contains(says), "{src}: {msg}");
    }
}

// ---- what the build writes -------------------------------------------------------

#[test]
fn an_items_state_is_written_as_its_item_components_and_its_kind_carries_them() {
    let Some(backend) = backend() else { return };
    if !item_engine(&backend) {
        return;
    }
    let linked = linked(build(&backend, &[("lantern.pta", LANTERN)]));
    let file = |path: &str| {
        linked
            .data_files
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, t)| t.clone())
            .unwrap_or_else(|| panic!("no {path}: {:?}", linked.data_files))
    };
    let components = file("data/item_components/lantern.ron");
    for want in [
        "id: \"game:lantern\"",
        "audience: ServerOnly",
        "id: \"game:lantern--public\"",
        "audience: Public",
        "identity: false",
        "patchable: true",
        "(name: \"fuel\", type: F64, default: 100.0)",
        "(name: \"lightings\", type: I64, default: 0)",
        "\"fuel\": Anchor(reducer: WeightedMean, max_distance: Unlimited)",
    ] {
        assert!(components.contains(want), "{want}\n{components}");
    }
    let patch = file("data/items/lantern.update.ron");
    for want in [
        "target: \"game:lantern\"",
        "Set(path: [\"components\", \"game:lantern\"], value: ())",
        "Set(path: [\"components\", \"game:lantern--public\"], value: ())",
        "\"manifold:active\"], value: (carried: true)",
    ] {
        assert!(patch.contains(want), "{want}\n{patch}");
    }
    // Not an entity's parts.
    let decls = declared(&backend, &linked);
    let parts: Vec<String> = items(at(&decls, "script.parts"))
        .iter()
        .map(|p| text(at(p, "component")).to_string())
        .collect();
    assert!(!parts.iter().any(|p| p.starts_with("lantern")), "{parts:?}");
}

#[test]
fn the_entity_system_hears_its_items_stacks_through_an_item_scope() {
    let Some(backend) = backend() else { return };
    if !item_engine(&backend) {
        return;
    }
    let linked = linked(build(&backend, &[("lantern.pta", LANTERN)]));
    let decls = declared(&backend, &linked);
    let scopes = items(at(&decls, "script.item_scopes"));
    assert_eq!(scopes.len(), 1, "{scopes:?}");
    assert_eq!(text(at(&scopes[0], "system")), "entity_events");
    assert_eq!(text(at(&scopes[0], "component")), "game:lantern");
    let bit = |name: &str| backend.bundle.description.event("Entity", name).unwrap().bit;
    assert_eq!(
        uint(at(&scopes[0], "kinds")),
        (1u64 << bit("equipped")) | (1u64 << bit("unequipped"))
    );
}

// ---- a run -----------------------------------------------------------------------

/// One `HostEvent::Entity` record carrying `EntityEvent::ItemActive` for a lantern
/// in hotbar slot 2 of entity 4 (lasting id 40).
fn activity(backend: &patina_manifold::Backend, equipped: bool, cause: u64) -> Vec<u8> {
    let schemas = &backend.bundle.schemas;
    let entity = schemas.variant("HostEvent", "Entity").unwrap().index;
    let active = schemas.variant("EntityEvent", "ItemActive").unwrap().index;
    let mut ev = Vec::new();
    varint(u64::from(active), &mut ev);
    varint(4, &mut ev); // holder: handle
    varint(40, &mut ev); // and lasting id
    ev.push(u8::from(equipped));
    varint(1, &mut ev); // slot: Carried
    varint(12, &mut ev);
    ev.extend(b"game:lantern");
    ev.push(0); // no uid
    varint(3, &mut ev); // count
    varint(cause, &mut ev);
    ev.push(1); // place
    ev.push(0); // section
    varint(2, &mut ev); // index
    varint(77, &mut ev); // identity
    let mut rec = Vec::new();
    varint(1, &mut rec);
    varint(5, &mut rec);
    varint(u64::from(entity), &mut rec);
    varint(ev.len() as u64, &mut rec);
    rec.extend(ev);
    rec
}

type Writes = Rc<RefCell<Vec<(String, Vec<u8>)>>>;

fn run_activity(equipped: bool, cause: u64) -> Option<(Writes, Vec<String>)> {
    let backend = backend()?;
    if !item_engine(&backend) {
        return None;
    }
    let linked = linked(build(&backend, &[("lantern.pta", LANTERN)]));
    let rec = activity(&backend, equipped, cause);
    let mut h = Scripted::new();
    h.on("manifold:core/host-events#handled", |_, _| Ok(vec![]));
    h.on("manifold:core/journal#begin", |_, _| Ok(vec![Val::I32(1)]));
    h.on("manifold:core/journal#commit", |_, _| Ok(vec![Val::I32(1)]));
    h.on("manifold:core/diagnostics#enter", |_, _| Ok(vec![]));
    h.on("manifold:core/diagnostics#leave", |_, _| Ok(vec![]));
    h.on("manifold:core/host-events#take-events", move |cx, args| {
        let rp = args[0].i32() as u32;
        let at = cx.alloc(&rec);
        cx.u32(rp, at);
        cx.u32(rp + 4, rec.len() as u32);
        Ok(vec![])
    });
    let reads: Rc<RefCell<Vec<String>>> = Rc::default();
    let read_keys = Rc::clone(&reads);
    // A new stack: no state yet, so the kind's (the declared starting values).
    h.on("manifold:item/amounts#read-state", move |cx, args| {
        assert_eq!(args[0].i64(), 4, "the holder");
        assert_eq!(args[1].i32(), 0, "the section");
        assert_eq!(args[2].i32(), 2, "the index");
        read_keys
            .borrow_mut()
            .push(cx.text(args[3], args[4]));
        let rp = args[5].i32() as u32;
        for k in 0..3 {
            cx.u64(rp + 8 * k, 0);
        }
        Ok(vec![])
    });
    let writes: Writes = Rc::default();
    let written = Rc::clone(&writes);
    h.on("manifold:item/amounts#write-state", move |cx, args| {
        assert_eq!(cx.text(args[3], args[4]), "game:lantern", "the kind it saw");
        assert_eq!(args[5].i32(), 0, "no uid");
        let key = cx.text(args[7], args[8]);
        written.borrow_mut().push((key, cx.bytes(args[9], args[10])));
        ok(cx, args)
    });
    let mut run = Run::new(&linked, h);
    run.call("patina.sys.entity", &[Val::I32(1)]).unwrap();
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
    let keys = reads.borrow().clone();
    Some((writes, keys))
}

#[test]
fn an_equip_runs_on_equipped_with_the_stacks_state_and_writes_back_what_changed() {
    let Some((writes, reads)) = run_activity(true, 0) else {
        return;
    };
    assert_eq!(reads, ["game:lantern", "game:lantern--public"]);
    let mut got = writes.borrow().clone();
    got.sort();
    assert_eq!(
        got,
        vec![
            ("game:lantern".to_string(), Bytes::default().int(1).done()),
            (
                "game:lantern--public".to_string(),
                Bytes::default().float(99.0).done()
            ),
        ]
    );
}

#[test]
fn an_unequip_runs_on_unequipped_and_a_load_or_an_unload_runs_neither() {
    let Some((writes, _)) = run_activity(false, 0) else {
        return;
    };
    assert_eq!(
        *writes.borrow(),
        vec![(
            "game:lantern--public".to_string(),
            Bytes::default().float(99.5).done()
        )],
        "only fuel changed"
    );
    // A load (cause 1) with no `on load`, and an unload (cause 2): nothing runs.
    for (equipped, cause) in [(true, 1), (false, 2)] {
        let (writes, reads) = run_activity(equipped, cause).expect("an engine");
        assert!(writes.borrow().is_empty() && reads.is_empty(), "cause {cause}");
    }
}
