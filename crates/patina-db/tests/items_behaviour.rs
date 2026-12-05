//! items-1: an item kind's behaviour (`item Lantern { … }`, O6). Its vars live on
//! each stack in the mod's item components, which the build writes as data (with
//! the kind's patch that carries them); its handlers hear their stacks' activity
//! through an item scope, and a run reads and writes its stack's state
//! (`amounts.read-state` / `write-state`). Fails without an engine that has them.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_host::Value;
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::decls::type_id;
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
            "P0872",
            "no `on every`",
        ),
        (
            "item Torch {\n    on use(other) {\n    }\n}\n",
            "P0873",
            "its own events",
        ),
        (
            "item Torch {\n    var name = \"x\" merge .mean\n}\n",
            "P0874",
            "merge numbers",
        ),
        (
            "item Torch {\n    var heat = 1 merge .equal\n}\n",
            "P0875",
            "make it `sync var`",
        ),
        (
            "item Torch {\n    var lit = 0 merge .avg\n}\n",
            "P0874",
            "no merge rule",
        ),
        (
            "item Torch {\n    var owner: Entity? = none\n}\n",
            "P0877",
            "can't keep",
        ),
        (
            "component Bag {\n    var n = 0 merge .max\n}\n",
            "P0879",
            "an item's vars",
        ),
        (
            "item Torch {\n    event lit(by: int)\n}\n",
            "P0880",
            "no events of its own",
        ),
        ("pub item Torch {\n}\n", "P0881", "no `pub`"),
        (
            "item Torch {\n    on equipped {\n        entity.despawn()\n    }\n}\n",
            "P0465",
            "`holder`",
        ),
        (
            "item Torch {\n    var heat = 0\n    on equipped(slot: Slot) {\n        wait 1s\n        heat += 1\n    }\n}\n",
            "P0882",
            "an item's handler doesn't wait",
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

/// R12.1: an item's `upgrade(old)` is declared for each of its parts that keeps
/// vars, by local name, so the engine upgrades a stack's values saved by an older
/// release where they migrate.
#[test]
fn an_items_upgrade_is_declared_for_its_parts() {
    let Some(backend) = backend() else { return };
    if !item_engine(&backend) {
        return;
    }
    let src = "item Lantern: Carried {\n    sync var fuel = 100.0\n    var lit = 0\n\n    upgrade(old) {\n        lit = 1\n    }\n}\n";
    let linked = linked(build(&backend, &[("lantern.pta", src)]));
    let decls = declared(&backend, &linked);
    let upgrades: Vec<String> = items(at(&decls, "script.upgrades"))
        .iter()
        .map(|u| text(at(u, "component")).to_string())
        .collect();
    assert_eq!(upgrades, ["lantern", "lantern--public"]);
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
    let bit = |name: &str| {
        backend
            .bundle
            .description
            .event("Entity", name)
            .unwrap()
            .bit
    };
    assert_eq!(
        uint(at(&scopes[0], "kinds")),
        (1u64 << bit("equipped")) | (1u64 << bit("unequipped"))
    );
}

// ---- a run -----------------------------------------------------------------------

/// One `HostEvent::Entity` record carrying `EntityEvent::ItemActive` for a lantern
/// in hotbar slot 2 of entity 4 (lasting id 40).
fn activity(backend: &patina_manifold::Backend, equipped: bool, cause: u64) -> Vec<u8> {
    activity_of(backend, "game:lantern", equipped, cause)
}

/// [`activity`] for a stack of kind `kind`.
fn activity_of(
    backend: &patina_manifold::Backend,
    kind: &str,
    equipped: bool,
    cause: u64,
) -> Vec<u8> {
    let schemas = &backend.bundle.schemas;
    let entity = schemas.variant("HostEvent", "Entity").unwrap().index;
    let active = schemas.variant("EntityEvent", "ItemActive").unwrap().index;
    let mut ev = Vec::new();
    varint(u64::from(active), &mut ev);
    varint(4, &mut ev); // holder: handle
    varint(40, &mut ev); // and lasting id
    ev.push(u8::from(equipped));
    varint(1, &mut ev); // slot: Carried
    varint(kind.len() as u64, &mut ev);
    ev.extend(kind.as_bytes());
    ev.push(0); // no uid
    varint(3, &mut ev); // count
    varint(cause, &mut ev);
    ev.push(1); // place
    ev.push(0); // section
    varint(2, &mut ev); // index
    varint(77, &mut ev); // identity
    varint(55, &mut ev); // shared: within the session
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
        read_keys.borrow_mut().push(cx.text(args[3], args[4]));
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
        written
            .borrow_mut()
            .push((key, cx.bytes(args[9], args[10])));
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
        assert!(
            writes.borrow().is_empty() && reads.is_empty(),
            "cause {cause}"
        );
    }
}

/// A function an item starts may wait: its task belongs to the item, owned on its
/// holder (lasting id 40) by the item component's type id xor the item's lasting
/// identity (77) [items-1, I-E5].
#[test]
fn an_items_started_function_is_a_task_the_item_owns() {
    let Some(backend) = backend() else { return };
    if backend.bundle.description.features.get("item_tasks") != Some(&true) {
        return;
    }
    let candle = "item Candle: Carried {
    var burnt = 0
    on equipped(slot: Slot) {
        start burn()
    }
    fn burn() {
        defer { world.tell(\"out\") }
        while true {
            wait 1s
            burnt += 1
        }
    }
}
";
    let linked = linked(build(&backend, &[("candle.pta", candle)]));
    let rec = activity_of(&backend, "game:candle", true, 0);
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
    h.on("manifold:item/amounts#read-state", |cx, args| {
        let rp = args[5].i32() as u32;
        for k in 0..3 {
            cx.u64(rp + 8 * k, 0);
        }
        Ok(vec![])
    });
    let spawned: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let seen = Rc::clone(&spawned);
    h.on("manifold:core/tasks#start", move |cx, args| {
        seen.borrow_mut().push(cx.bytes(args[0], args[1]));
        ok(cx, args)
    });
    let mut run = Run::new(&linked, h);
    run.call("patina.sys.entity", &[Val::I32(1)]).unwrap();
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
    let spawned = spawned.borrow();
    assert_eq!(spawned.len(), 1, "one task started");
    // `TaskSpawn { owner: TaskOwner { entity, component }, .. }`, varints.
    let mut p = 0;
    let mut varint_at = || {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let b = spawned[0][p];
            p += 1;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return v;
            }
            shift += 7;
        }
    };
    assert_eq!(varint_at(), 40, "owned on its holder");
    assert_eq!(
        varint_at(),
        patina_manifold::decls::type_id("game:candle") ^ 77,
        "by the item's component and its lasting identity"
    );
}

// ---- a predicted press -----------------------------------------------------------

const TORCH: &str = "item Torch: Carried {
    sync var fuel = 10.0
    var lit = 0
    predicted on press(@game:cast) {
        if fuel > 0.0 {
            fuel -= 1.0
            server { lit += 1 }
        }
    }
}
";

/// A `ReactionCallWire` for body `entity` naming the `ordinal`th active item.
fn item_press(server: bool, entity: u64, ordinal: u8) -> Vec<u8> {
    item_reaction(server, entity, ordinal, Trigger::Press)
}

/// A `ReactionCallWire` of `trigger` for body `entity` naming the `ordinal`th active
/// item.
fn item_reaction(server: bool, entity: u64, ordinal: u8, trigger: Trigger) -> Vec<u8> {
    let mut out = reaction(server, entity, trigger);
    // `item: Option<u8>` follows input_tick, seq, server, player and entity, each
    // a varint or a byte; `reaction` writes none there.
    let mut at = 0;
    for _ in 0..2 {
        while out[at] & 0x80 != 0 {
            at += 1;
        }
        at += 1;
    }
    at += 1; // server
    for _ in 0..2 {
        while out[at] & 0x80 != 0 {
            at += 1;
        }
        at += 1;
    }
    assert_eq!(out[at], 0, "no item");
    out.splice(at..=at, [1, ordinal]);
    out
}

/// One `amounts.active-item` in its canonical form: a carried torch in section 0,
/// slot 2, with the server's identity when `identity` is some.
fn torch_entry(cx: &mut patina_interp::scripted::Cx<'_>, identity: Option<u64>) -> u32 {
    let kind = cx.alloc(b"game:torch");
    let mut rec = vec![0u8; 80];
    rec[0..4].copy_from_slice(&kind.to_le_bytes());
    rec[4..8].copy_from_slice(&10u32.to_le_bytes());
    // uid: none (8); count (24); slot: none, carried (28).
    rec[24..28].copy_from_slice(&1u32.to_le_bytes());
    // place: some { section 0, index 2 } (40, payload at 44).
    rec[40] = 1;
    rec[44] = 0;
    rec[48..52].copy_from_slice(&2u32.to_le_bytes());
    rec[56..64].copy_from_slice(&5u64.to_le_bytes()); // shared
    if let Some(id) = identity {
        rec[64] = 1;
        rec[72..80].copy_from_slice(&id.to_le_bytes());
    }
    cx.alloc(&rec)
}

/// The press on the machine `server` names: the state keys read (and by which
/// call), and the writes kept.
fn press_torch(server: bool) -> Option<(Vec<(String, String)>, Writes)> {
    press_torch_with(server, TORCH).map(|(reads, writes, _)| (reads, writes))
}

/// The cooldown calls a run made: which, on which body, by which key.
type Cooldowns = Rc<RefCell<Vec<(String, i64, String)>>>;

/// A press's state keys read (and by which call), the writes kept, and the cooldown
/// calls made.
type Pressed = (Vec<(String, String)>, Writes, Cooldowns);

/// [`press_torch`] of the torch `src`, with the cooldown calls it made.
fn press_torch_with(server: bool, src: &str) -> Option<Pressed> {
    press_torch_hosted(server, src, |_, _| {})
}

/// [`press_torch_with`], the host given more answers by `more` first.
fn press_torch_hosted(
    server: bool,
    src: &str,
    more: impl FnOnce(&mut Scripted, &patina_manifold::Backend),
) -> Option<Pressed> {
    run_torch(
        server,
        src,
        "patina.predicted.Torch.press@game:cast",
        item_press(server, 4, 0),
        more,
    )
}

/// A predicted torch handler's run, `entry` called with the reaction `bytes`, on the
/// machine `server` names, the host given more answers by `more` first: as
/// [`press_torch_with`].
fn run_torch(
    server: bool,
    src: &str,
    entry: &str,
    bytes: Vec<u8>,
    more: impl FnOnce(&mut Scripted, &patina_manifold::Backend),
) -> Option<Pressed> {
    let backend = backend()?;
    let features = &backend.bundle.description.features;
    if features.get("item_predicted") != Some(&true)
        || features.get("item_predicted_writes") != Some(&true)
    {
        return None;
    }
    let linked = linked(build(&backend, &[("torch.pta", src)]));
    let mut h = Scripted::new();
    h.server = server;
    more(&mut h, &backend);
    h.on("manifold:core/diagnostics#enter", |_, _| Ok(vec![]));
    h.on("manifold:core/diagnostics#leave", |_, _| Ok(vec![]));
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        // ok(some({ entity: 4, id: 40 })).
        let rp = args[1].i32() as u32;
        cx.u64(rp, 0);
        cx.u64(rp + 8, 1);
        cx.u64(rp + 16, 4);
        cx.u64(rp + 24, 40);
        Ok(vec![])
    });
    h.on("manifold:item/amounts#active-with", move |cx, args| {
        assert_eq!(args[0].i64(), 4, "the presser's body");
        assert_eq!(cx.text(args[1], args[2]), "game:torch");
        let e = torch_entry(cx, server.then_some(77));
        let rp = args[3].i32() as u32;
        cx.u64(rp, 0);
        cx.u32(rp + 8, e);
        cx.u32(rp + 12, 1);
        Ok(vec![])
    });
    let reads: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
    for call in ["read-state", "state-of"] {
        let seen = Rc::clone(&reads);
        h.on(&format!("manifold:item/amounts#{call}"), move |cx, args| {
            assert_eq!((args[1].i32(), args[2].i32()), (0, 2), "the torch's slot");
            seen.borrow_mut()
                .push((call.to_string(), cx.text(args[3], args[4])));
            let rp = args[5].i32() as u32;
            for k in 0..3 {
                cx.u64(rp + 8 * k, 0);
            }
            Ok(vec![])
        });
    }
    let writes: Writes = Rc::default();
    let written = Rc::clone(&writes);
    h.on("manifold:item/amounts#write-state", move |cx, args| {
        let key = cx.text(args[7], args[8]);
        written
            .borrow_mut()
            .push((key, cx.bytes(args[9], args[10])));
        ok(cx, args)
    });
    let cooldowns: Cooldowns = Rc::default();
    for call in ["cooldown-ready-of", "start-cooldown-of"] {
        let seen = Rc::clone(&cooldowns);
        h.on(
            &format!("manifold:entity/predicted#{call}"),
            move |cx, args| {
                seen.borrow_mut().push((
                    call.to_string(),
                    args[0].i64(),
                    cx.text(args[1], args[2]),
                ));
                Ok(match call {
                    "cooldown-ready-of" => vec![Val::I32(1)],
                    _ => vec![],
                })
            },
        );
    }
    // An item's own cooldown [O6]: on which body, by which key, for which item
    // (`key@item`), and a start's ticks.
    for call in ["item-cooldown-ready-of", "start-item-cooldown-of"] {
        let seen = Rc::clone(&cooldowns);
        h.on(
            &format!("manifold:entity/predicted#{call}"),
            move |cx, args| {
                let mut said = format!("{}@{}", cx.text(args[2], args[3]), args[1].i64());
                if call == "start-item-cooldown-of" {
                    said.push_str(&format!(" for {}", args[4].i32()));
                }
                seen.borrow_mut()
                    .push((call.to_string(), args[0].i64(), said));
                Ok(match call {
                    "item-cooldown-ready-of" => vec![Val::I32(1)],
                    _ => vec![],
                })
            },
        );
    }
    let mut run = Run::new(&linked, h);
    let input = 3u32 << 20;
    run.m.mem.ensure(input + bytes.len() as u32 + 8);
    run.m.mem.write(input, &bytes).unwrap();
    run.m.host.predicted = true;
    run.call(
        entry,
        &[
            Val::I32(1),
            Val::I32(input as i32),
            Val::I32(bytes.len() as i32),
        ],
    )
    .expect("the press runs");
    run.m.host.predicted = false;
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
    let reads = reads.borrow().clone();
    Some((reads, writes, cooldowns))
}

/// Q42 (owner, 2026-12-05): an item's code may hear the end of a motion, as a
/// predicted handler. Its build declares the handler on the item's kind, heard on a
/// motion's end (the engine hands an end to the item whose reaction started the
/// motion, for that item alone), and its run is the stack's, as a press's is: it is
/// told why, and reads and writes the stack's synced state on both machines.
#[test]
fn an_item_hears_the_end_of_a_motion_its_reaction_started() {
    let Some(backend) = backend() else { return };
    if !item_engine(&backend) {
        return;
    }
    let src = "struct Zip: Motion {
    speed: speed

    fn step(body: Body, input: StepInput) -> Step {
        let east: Vec3 = .east
        return .keep(east * speed)
    }
}

item Torch: Carried {
    sync var fuel = 10.0
    predicted on press(@game:cast) {
        holder.motion.start(Zip(speed: 1m/s), until: .after(1s))
    }
    predicted on entity.motion.ended(why: MotionEnd) {
        if why == .timed_out {
            fuel -= 2.0
        }
    }
}
";
    let linked = linked(build(&backend, &[("torch.pta", src)]));
    let decls = declared(&backend, &linked);
    let handlers = items(at(at(&decls, "script"), "predicted_handlers"));
    let ended: Vec<&Value> = handlers
        .iter()
        .filter(|h| at(h, "trigger") == &Value::unit("MotionEnded"))
        .collect();
    assert_eq!(ended.len(), 1, "{handlers:#?}");
    assert_eq!(
        at(ended[0], "target"),
        &Value::variant("Item", Value::str("game:torch")),
        "heard for the item's stacks"
    );
    assert_eq!(text(at(ended[0], "name")), "Torch.on entity.motion.ended");
    // The end, timed out (6), for the presser's first active torch: its synced
    // fuel is written on both machines.
    for server in [false, true] {
        let Some((_, writes, _)) = run_torch(
            server,
            src,
            "patina.predicted.Torch.entity.motion.ended",
            item_reaction(server, 4, 0, Trigger::MotionEnded { reason: 6 }),
            |_, _| {},
        ) else {
            return;
        };
        assert_eq!(
            writes
                .borrow()
                .iter()
                .find(|(k, _)| k == "game:torch--public")
                .map(|(_, v)| v.clone()),
            Some(Bytes::default().float(8.0).done()),
            "server {server}"
        );
    }
}

/// R12.4: a predicted press reads the item's synced state as each machine shows it,
/// and its synced write is the reaction's on both machines (outside a server block,
/// so the host journals it on each); its plain part is the server's alone.
#[test]
fn a_predicted_press_reads_and_writes_the_items_synced_state_on_both_machines() {
    // The presser's machine: its synced part as it shows it, and its write of it;
    // the server's own part is neither read nor written there.
    let Some((reads, writes)) = press_torch(false) else {
        return;
    };
    assert_eq!(
        reads,
        vec![("state-of".to_string(), "game:torch--public".to_string())]
    );
    assert_eq!(
        writes.borrow().clone(),
        vec![(
            "game:torch--public".to_string(),
            Bytes::default().float(9.0).done()
        )]
    );
    // The server: both parts through its drafts, the synced write as the presser's,
    // and what `server { }` changed kept.
    let (reads, writes) = press_torch(true).expect("an engine");
    assert_eq!(
        reads,
        vec![
            ("read-state".to_string(), "game:torch".to_string()),
            ("read-state".to_string(), "game:torch--public".to_string()),
        ]
    );
    let mut got = writes.borrow().clone();
    got.sort();
    assert_eq!(
        got,
        vec![
            ("game:torch".to_string(), Bytes::default().int(1).done()),
            (
                "game:torch--public".to_string(),
                Bytes::default().float(9.0).done()
            ),
        ]
    );
}

/// R12.4: an item's synced var changed inside `server { }` of a predicted handler
/// is the server's alone, so the machines would disagree about it, as an entity's
/// synced var would (P0834).
#[test]
fn a_predicted_items_synced_write_inside_server_is_refused() {
    let Some(backend) = backend() else { return };
    let src = "item Torch {\n    sync var fuel = 10.0\n    predicted on press(@game:cast) {\n        server { fuel -= 1.0 }\n    }\n}\n";
    let b = build(&backend, &[("torch.pta", src)]);
    let (code, msg) = first_error(&b);
    assert_eq!(code, "P0834", "{msg}");
}

/// R8: an item's plain `on press` is server code. It runs in the press's own
/// reaction for the stack the reaction names, on the server alone: the presser's
/// machine reads and writes nothing, and the server reads the stack through its
/// drafts and keeps what the handler changed.
#[test]
fn a_plain_item_press_runs_on_the_server_in_its_reaction() {
    const PLAIN: &str = "item Torch: Carried {
    sync var fuel = 10.0
    var lit = 0
    on press(@game:cast) {
        fuel -= 1.0
        lit += 1
    }
}
";
    let Some((reads, writes, _)) = press_torch_with(false, PLAIN) else {
        return;
    };
    assert!(reads.is_empty(), "{reads:?}");
    assert!(writes.borrow().is_empty(), "{:?}", writes.borrow());
    let (reads, writes, _) = press_torch_with(true, PLAIN).expect("an engine");
    assert_eq!(
        reads,
        vec![
            ("read-state".to_string(), "game:torch".to_string()),
            ("read-state".to_string(), "game:torch--public".to_string()),
        ]
    );
    let mut got = writes.borrow().clone();
    got.sort();
    assert_eq!(
        got,
        vec![
            ("game:torch".to_string(), Bytes::default().int(1).done()),
            (
                "game:torch--public".to_string(),
                Bytes::default().float(9.0).done()
            ),
        ]
    );
}

/// B6, the owner's Q35 (2026-12-05): an item's plain press is its presser's run, so its
/// edit acts as them, by their connection and durable id, not as the mod.
#[test]
fn a_plain_item_presss_edit_acts_as_the_presser() {
    const EDITS: &str = "item Torch: Carried {
    sync var fuel = 10.0
    var lit = 0
    on press(@game:cast) {
        world.set_block(BlockPos(x: 1, y: 2, z: 3), to: @base:stone) ?? return
        lit += 1
    }
}
";
    type Actor = (i32, i64, i64, i64);
    let actors: Rc<RefCell<Vec<Actor>>> = Rc::default();
    let seen = Rc::clone(&actors);
    let Some((_, writes, _)) = press_torch_hosted(true, EDITS, move |h, backend| {
        players_mocks(h, backend, || {
            vec![Connected {
                peer: 9,
                high: 0x0101,
                low: 0x0202,
                body: Some((4, 40)),
            }]
        });
        h.on("manifold:entity/entity#asset-id", |cx, args| {
            let rp = args[4].i32() as u32;
            cx.u8(rp, 0);
            cx.u8(rp + 4, 1);
            cx.u32(rp + 8, 7);
            Ok(vec![])
        });
        h.on("manifold:world/block-values#default-value", |cx, args| {
            let rp = args[1].i32() as u32;
            cx.u8(rp, 0);
            cx.u32(rp + 4, 700);
            Ok(vec![])
        });
        h.on("manifold:world/world-edit#set-block", move |cx, args| {
            seen.borrow_mut()
                .push((args[0].i32(), args[1].i64(), args[2].i64(), args[3].i64()));
            cx.u8(args[args.len() - 1].i32() as u32, 0);
            Ok(vec![])
        });
    }) else {
        return;
    };
    assert_eq!(
        actors.borrow().as_slice(),
        [(0, 9, 0x0101, 0x0202)],
        "as the player who pressed, not the mod"
    );
    assert!(
        writes
            .borrow()
            .iter()
            .any(|(k, b)| k == "game:torch" && *b == Bytes::default().int(1).done()),
        "{:?}",
        writes.borrow()
    );
}

/// R5: `item.cooldown_ready` and `item.start_cooldown` are the holder's reaction
/// cooldown, keyed for the item alone by its identity within the session
/// (`active-item.shared`, 5 here), which both machines know: the presser's machine
/// and the server ask the same body for the same key.
#[test]
fn an_items_cooldown_is_its_holders_keyed_by_the_item() {
    const WAND: &str = "item Torch: Carried {
    sync var charges = 3
    predicted on press(@game:cast) {
        if item.cooldown_ready(\"zap\") && item.count > 0 {
            item.start_cooldown(\"zap\", for: 2s)
        }
    }
}
";
    for server in [false, true] {
        let Some((_, writes, cooldowns)) = press_torch_with(server, WAND) else {
            return;
        };
        assert!(writes.borrow().is_empty(), "{:?}", writes.borrow());
        assert_eq!(
            *cooldowns.borrow(),
            vec![
                ("cooldown-ready-of".to_string(), 4, "zap#5".to_string()),
                ("start-cooldown-of".to_string(), 4, "zap#5".to_string()),
            ],
            "on the {} ",
            if server {
                "server"
            } else {
                "presser's machine"
            }
        );
    }
}

/// O6 (the owner's decision, 2026-12-04): an item's own cooldown, read and started
/// on the body the item is active on (`holder.item_cooldown_ready(key, item:
/// item.id)`), by the item's id, on both machines alike: the engine keeps its time
/// on the item and gives it to whichever body the item is active on.
#[test]
fn an_items_own_cooldown_is_read_and_started_on_its_body_by_its_id() {
    const WAND: &str = "item Torch: Carried {
    sync var charges = 3
    predicted on press(@game:cast) {
        if holder.item_cooldown_ready(\"zap\", item: item.id) {
            holder.start_item_cooldown(\"zap\", item: item.id, for: 2s)
        }
    }
}
";
    for server in [false, true] {
        let Some((_, writes, cooldowns)) = press_torch_with(server, WAND) else {
            return;
        };
        assert!(writes.borrow().is_empty(), "{:?}", writes.borrow());
        assert_eq!(
            *cooldowns.borrow(),
            vec![
                ("item-cooldown-ready-of".to_string(), 4, "zap@5".to_string()),
                (
                    "start-item-cooldown-of".to_string(),
                    4,
                    "zap@5 for 80".to_string()
                ),
            ],
            "on the {}",
            if server {
                "server"
            } else {
                "presser's machine"
            }
        );
    }
}

/// R12.3: client code reads the items the player at this machine holds, `me.Wand`, as
/// their machine shows them: a `Wand?` whose synced vars are its fields, through the
/// engine's `held` reads. A plain `var` never leaves the server (P0884), and only
/// client code reads `me`'s items (P0883).
#[test]
fn client_code_reads_the_synced_vars_of_an_item_the_player_holds() {
    let Some(backend) = backend() else { return };
    if !item_engine(&backend)
        || backend
            .bundle
            .description
            .member("Client", "held_items")
            .is_err()
    {
        return;
    }
    const WAND: &str = "item Wand: Carried {
    sync var charges = 3
    var casts = 0
}
";
    let hud = "client component WandHud {
    var shown = 0

    on frame {
        if let w = me.Wand {
            shown = w.charges
        }
    }
}
";
    let b = build(&backend, &[("wand.pta", WAND), ("hud.pta", hud)]);
    let linked = linked(b);
    let imports: Vec<String> = linked
        .pir
        .imports
        .iter()
        .map(|i| format!("{}#{}", i.module, i.name))
        .collect();
    for want in ["held@", "#active-with", "#state-of"] {
        assert!(
            imports
                .iter()
                .any(|i| i.contains("manifold:item/held") && i.contains(want)),
            "{want}: {imports:?}"
        );
    }

    let plain = hud.replace("w.charges", "w.casts");
    let b = build(&backend, &[("wand.pta", WAND), ("hud.pta", &plain)]);
    let (code, msg) = first_error(&b);
    assert_eq!(code, "P0884", "{msg}");

    let server = "component Shop {
    var seen = 0

    on use(by: Player) {
        if let w = by.Wand {
            seen = w.charges
        }
    }
}
";
    let b = build(&backend, &[("wand.pta", WAND), ("shop.pta", server)]);
    let (code, msg) = first_error(&b);
    assert_eq!(code, "P0883", "{msg}");
}

// ---- R12.5: traits offered by items ------------------------------------------------

/// Whether the engine calls traits on items' stacks (`features.item_offers`).
fn item_offers(backend: &patina_manifold::Backend) -> bool {
    item_engine(backend) && backend.bundle.description.features.get("item_offers") == Some(&true)
}

const LAMP: &str = "pub trait Glowing {
    fn glow(by: int) acts
}

item Lamp: Carried, Glowing {
    sync var lit = 0

    fn glow(by: int) acts {
        lit += by
    }
}
";

/// R12.5: an item offers a trait on its stacks. The offer is declared under the
/// item's offer id (`<key>#item`), by the trait function's id, and the mod exports
/// `plugin-item-calls`. The engine's call names a stack: the function runs on it as
/// `item`, reading the stack's state through the caller's drafts and writing back
/// what it changed, at the stack's place.
#[test]
fn an_item_offers_a_trait_on_its_stacks_through_its_own_export() {
    let Some(backend) = backend() else { return };
    if !item_offers(&backend) {
        return;
    }
    let linked = linked(build(&backend, &[("lamp.pta", LAMP)]));
    let decls = declared(&backend, &linked);
    let calls = at(&decls, "calls");
    let glow = type_id("game::Glowing::glow");
    let offers: Vec<(u64, u64)> = items(at(calls, "offers"))
        .iter()
        .map(|o| (uint(at(o, "component")), uint(at(o, "method"))))
        .collect();
    assert!(
        offers.contains(&(type_id("game:lamp#item"), glow)),
        "{offers:x?}"
    );
    assert!(
        linked
            .pir
            .exports
            .iter()
            .any(|e| e.name.contains("plugin-item-calls") && e.name.ends_with("#call-on-item")),
        "the item calls' export"
    );

    // The engine's call: `glow(2)` on the lamp in slot 2 of section 0 of entity 4.
    let mut h = Scripted::new();
    h.on("manifold:core/diagnostics#enter", |_, _| Ok(vec![]));
    h.on("manifold:core/diagnostics#leave", |_, _| Ok(vec![]));
    h.on(
        "manifold:ecs/resource-bundle#[resource-drop]resource-bundle-handle",
        |_, _| Ok(vec![]),
    );
    let reads: Rc<RefCell<Vec<String>>> = Rc::default();
    let read_keys = Rc::clone(&reads);
    h.on("manifold:item/amounts#read-state", move |cx, args| {
        assert_eq!(
            (args[0].i64(), args[1].i32(), args[2].i32()),
            (4, 0, 2),
            "the stack the call named"
        );
        read_keys.borrow_mut().push(cx.text(args[3], args[4]));
        let rp = args[5].i32() as u32;
        for k in 0..3 {
            cx.u64(rp + 8 * k, 0);
        }
        Ok(vec![])
    });
    let writes: Writes = Rc::default();
    let written = Rc::clone(&writes);
    h.on("manifold:item/amounts#write-state", move |cx, args| {
        assert_eq!((args[0].i64(), args[1].i32(), args[2].i32()), (4, 0, 2));
        assert_eq!(cx.text(args[3], args[4]), "game:lamp", "the kind it saw");
        let key = cx.text(args[7], args[8]);
        written
            .borrow_mut()
            .push((key, cx.bytes(args[9], args[10])));
        ok(cx, args)
    });
    let mut run = Run::new(&linked, h);
    // The export's parameters, past the flat limit: one record in memory, in the
    // canonical layout (the bundle, the caller, the stack, the function, the args).
    const CALL: u32 = 3 << 20;
    const KIND: u32 = CALL + 256;
    const ARGS: u32 = CALL + 512;
    run.m.mem.ensure(CALL + 1024);
    let mut rec = vec![0u8; 104];
    let put = |rec: &mut Vec<u8>, at: usize, bytes: &[u8]| {
        rec[at..at + bytes.len()].copy_from_slice(bytes)
    };
    put(&mut rec, 0, &1u32.to_le_bytes()); // bundle
    put(&mut rec, 16, &4u64.to_le_bytes()); // holder
    put(&mut rec, 24, &40u64.to_le_bytes()); // holder id
    put(&mut rec, 32, &[0]); // section
    put(&mut rec, 36, &2u32.to_le_bytes()); // index
    put(&mut rec, 40, &KIND.to_le_bytes()); // kind
    put(&mut rec, 44, &9u32.to_le_bytes());
    put(&mut rec, 48, &[0]); // no uid
    put(&mut rec, 64, &3u32.to_le_bytes()); // count
    put(&mut rec, 72, &55u64.to_le_bytes()); // shared
    put(&mut rec, 80, &77u64.to_le_bytes()); // identity
    let function = patina_manifold::offers::function_id("game", "Lamp.glow");
    put(&mut rec, 88, &function.to_le_bytes());
    put(&mut rec, 96, &ARGS.to_le_bytes());
    put(&mut rec, 100, &1u32.to_le_bytes());
    run.m.mem.write(CALL, &rec).unwrap();
    run.m.mem.write(KIND, b"game:lamp").unwrap();
    // `by: 2`, a zigzag varint.
    run.m.mem.write(ARGS, &[4]).unwrap();
    let export = linked
        .pir
        .exports
        .iter()
        .find(|e| e.name.ends_with("#call-on-item"))
        .map(|e| e.func.clone())
        .expect("the export");
    let reply = run
        .call(&export, &[Val::I32(CALL as i32)])
        .expect("the call runs");
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
    assert_eq!(
        run.m.mem.read(reply[0].i32() as u32, 1).unwrap(),
        [0],
        "returned"
    );
    // Its one part with vars, the synced one.
    assert_eq!(*reads.borrow(), ["game:lamp--public"]);
    assert_eq!(
        writes.borrow().clone(),
        vec![(
            "game:lamp--public".to_string(),
            Bytes::default().int(2).done()
        )],
        "`lit` written back, at the stack's place"
    );
}

/// Each `calls.call-on-item` a run made: the holder, the section, the index, the
/// method and the arguments.
type ItemCalls = Rc<RefCell<Vec<(i64, i32, i32, i64, Vec<u8>)>>>;

/// R12.5: `item.Glowing?.glow(…)` in an item's code calls the trait's function on
/// the item's own stack through the host, by the stack's place: `missing` (nothing
/// on its kind offers it) does nothing. The item's own offer is its own function.
/// One that gives a value is refused (P0908).
#[test]
fn an_item_calls_a_trait_on_its_own_stack_by_its_place() {
    let Some(backend) = backend() else { return };
    if !item_offers(&backend) {
        return;
    }
    const ROD: &str = "pub trait Glowing {
    fn glow(by: int) acts
    fn level() -> int
}

item Rod: Carried {
    on equipped(slot: Slot) {
        item.Glowing?.glow(2)
    }
}
";
    let linked = linked(build(&backend, &[("rod.pta", ROD)]));
    let rec = activity_of(&backend, "game:rod", true, 0);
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
    h.on("manifold:item/amounts#read-state", |cx, args| {
        let rp = args[5].i32() as u32;
        for k in 0..3 {
            cx.u64(rp + 8 * k, 0);
        }
        Ok(vec![])
    });
    let calls: ItemCalls = Rc::default();
    let seen = Rc::clone(&calls);
    h.on("manifold:interop/calls#call-on-item", move |cx, args| {
        seen.borrow_mut().push((
            args[0].i64(),
            args[1].i32(),
            args[2].i32(),
            args[3].i64(),
            cx.bytes(args[4], args[5]),
        ));
        // err(missing): nothing on the stack offers it.
        let rp = args[6].i32() as u32;
        cx.u32(rp, 1);
        cx.u32(rp + 4, 1);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.call("patina.sys.entity", &[Val::I32(1)]).unwrap();
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
    assert_eq!(
        *calls.borrow(),
        vec![(4, 0, 2, type_id("game::Glowing::glow") as i64, vec![4])],
        "on the stack's place, by the function's id, `by: 2`"
    );

    let giving = ROD.replace("item.Glowing?.glow(2)", "item.Glowing?.level()");
    let b = build(&backend, &[("rod.pta", &giving)]);
    let (code, msg) = first_error(&b);
    assert_eq!(code, "P0908", "{msg}");
}

// ---- O6: an item's id ----------------------------------------------------------------

/// O6 (the owner's decision, 2026-12-04): `item.id` is the item's identity within the
/// session (`active-item.shared`, 55 in the record), and another mod's `pub fn` takes
/// it as a value: the call carries the number, though the script never sees one. It
/// compares with `==` and keys a map.
#[test]
fn an_items_id_crosses_to_another_mods_function_as_its_value() {
    let Some(backend) = backend() else { return };
    let mut lib = patina_db::Db::new(std::sync::Arc::clone(&backend));
    lib.set_assets(assets());
    lib.set_namespace(Some("tracking".to_string()));
    lib.set_file(
        "scripts/tracker.pta",
        "pub component Tracker {
    sync var seen = 0
    pub fn saw(item id: ItemId) {
        let again = [id: 1]
        seen += again[id] ?? 0
    }
}
"
        .to_string(),
    );
    let b = lib.build("tracking-lib", &Default::default());
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "the tracker builds: {errors:#?}");
    let surface = lib.interface("tracking-lib");
    assert!(surface.text.contains("item id: ItemId"), "{}", surface.text);
    let rod = "item Rod: Carried {
    on equipped(slot: Slot) {
        let id = item.id
        if id == item.id {
            holder.Tracker.saw(item: id)
        }
    }
}
";
    let mut db = patina_db::Db::new(std::sync::Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file("scripts/rod.pta", rod.to_string());
    db.set_interfaces(vec![surface]);
    let linked = linked(db.build(MOD, &Default::default()));
    let rec = activity_of(&backend, "game:rod", true, 0);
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
    h.on("manifold:item/amounts#read-state", |cx, args| {
        let rp = args[5].i32() as u32;
        for k in 0..3 {
            cx.u64(rp + 8 * k, 0);
        }
        Ok(vec![])
    });
    // The holder (handle 4) carries the tracker, which the call asks first (Q37).
    h.parts.insert(
        (
            4,
            patina_manifold::xcalls::component_type("tracking", "Tracker"),
        ),
        Vec::new(),
    );
    let calls: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let seen = Rc::clone(&calls);
    h.on("manifold:interop/calls#call", move |cx, args| {
        seen.borrow_mut().push(cx.bytes(args[4], args[5]));
        cx.list_at(args[6].i32() as u32, 0, 4, &[]);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.call("patina.sys.entity", &[Val::I32(1)]).unwrap();
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
    // `item: 55`, its value as a varint, as a placed thing's id crosses.
    assert_eq!(*calls.borrow(), vec![vec![55]], "the id, by its value");
}

/// O6: an item's id lasts the session, so a server component's var keeps neither one
/// nor a map by them (P0407, which says why); a client component's var, which never
/// saves, keeps one. It is no number (P0301 where an int is wanted).
#[test]
fn an_items_id_is_kept_only_where_a_reload_cannot_outlive_it() {
    let Some(backend) = backend() else { return };
    for (src, says) in [
        (
            "component Log {\n    var last: ItemId? = none\n}\n",
            "lasts the session",
        ),
        (
            "component Log {\n    var uses: [ItemId: int] = [:]\n}\n",
            "lasts the session",
        ),
    ] {
        let b = build(&backend, &[("log.pta", src)]);
        let (code, msg) = first_error(&b);
        assert_eq!(code, "P0407", "{src}: {msg}");
        assert!(msg.contains(says), "{src}: {msg}");
    }
    let client = "client component Seen {\n    var last: ItemId? = none\n}\n";
    linked(build(&backend, &[("seen.pta", client)]));
    let number =
        "item Torch {\n    on equipped(slot: Slot) {\n        let n: int = item.id\n    }\n}\n";
    let b = build(&backend, &[("torch.pta", number)]);
    let (code, msg) = first_error(&b);
    assert_eq!(code, "P0301", "{msg}");
}
