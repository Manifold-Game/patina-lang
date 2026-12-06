//! Tier 1: input contexts from client code (`~/Documents/circuit-td/TIER-1.md`
//! section 2; the owner's decision of 2026-11-24: contexts stay data, code only
//! switches them). `me.input.enter(@game:placing)` is the engine's
//! `input.push-context`, `leave` its `pop-context` and `in` its `context-active`,
//! each with the context's key; a context is named as an asset the mod's
//! `data/declarations/contexts.ron` declares. A refused push is reported in this
//! machine's script log with the engine's reason and ends the handler, as a fault
//! does. Server code is refused all three (P0860), and an engine without them
//! builds no mod that uses them. `me.rumble(…)` is `input.play-haptic`, held to what
//! the engine takes. `me.would_use` is `input.use-target`, a `Use?`; `me.device` and
//! `me.gamepad` read `manifold:input_device_view`, and `on device_changed(to:)` is heard
//! from it once on a frame the device changed. Fails without an engine.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use patina_host::{HostBundle, Value};
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::Backend;
use patina_sema::Assets;
use review_backend_support::*;

const READ: &str = "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-resource";
const QUERY: &str = "manifold:ecs/resource-bundle#[method]resource-bundle-handle.query-entities";
const PUSH: &str = "manifold:input/input#push-context";
const POP: &str = "manifold:input/input#pop-context";
const ACTIVE: &str = "manifold:input/input#context-active";
const HAPTIC: &str = "manifold:input/input#play-haptic";
const REPORT: &str = "manifold:core/diagnostics#report";

/// The test mod's actions: a Local button.
const ACTIONS: &str = r#"[
    (key: "game:shop", kind: Button, scope: Local),
]"#;

/// The test mod's contexts, as the engine's `contexts.ron` writes one.
const CONTEXTS: &str = r#"[
    (
        id: "game:placing",
        kind: Layer,
        band: Game,
        priority: 100,
        cursor: Free,
        exclusive: false,
    ),
]"#;

fn input_assets() -> Assets {
    let mut a = assets();
    patina_manifold::assets::add_data_file(&mut a, "data/declarations/actions.ron", ACTIONS);
    patina_manifold::assets::add_data_file(&mut a, "data/declarations/contexts.ron", CONTEXTS);
    a
}

/// The proposal's builder: a press toggles the placing context. `after` counts the
/// presses that got past the switch, `left` the ones that found it on.
const BUILDER: &str = "component Hook {
    sync var n = 0
}

client component Builder {
    needs hook: Hook
    var after = 0
    var left = 0

    on press(@game:shop) {
        if me.input.in(@game:placing) {
            me.input.leave(@game:placing)
            left += 1
        } else {
            me.input.enter(@game:placing)
        }
        after += 1
    }
}
";

/// `manifold:local_player`: the body 4, a lasting id, the connection 9.
fn local_player() -> Vec<u8> {
    let mut b = Vec::new();
    varint(4, &mut b);
    b.extend([7u8; 16]);
    varint(9, &mut b);
    b
}

/// `manifold:action_catalog_view`: the keys by view handle.
fn catalog(keys: &[&str]) -> Vec<u8> {
    let mut b = Vec::new();
    varint(keys.len() as u64, &mut b);
    for k in keys {
        varint(k.len() as u64, &mut b);
        b.extend(k.as_bytes());
    }
    b
}

/// `manifold:action_states_view`: the tick, the three bit sets (each a list of
/// bytes, a bit per handle), no press counts and no values.
fn states(tick: u64, held: u8, pressed: u8) -> Vec<u8> {
    let mut b = Vec::new();
    varint(tick, &mut b);
    for bits in [held, pressed, 0] {
        varint(1, &mut b);
        b.push(bits);
    }
    varint(0, &mut b);
    varint(0, &mut b);
    b
}

/// The builder's client vars on entity 4: `after`, `left`.
fn counts(run: &mut Run<'_>) -> Vec<i64> {
    let bytes = &run.host().parts[&(4, part("builder--client"))];
    let mut at = 0;
    let mut ints = Vec::new();
    for _ in 0..2 {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let b = bytes[at];
            at += 1;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                break;
            }
            shift += 7;
        }
        ints.push(((v >> 1) as i64) ^ -((v & 1) as i64));
    }
    ints
}

fn systems_of<'v>(decls: &'v Value, side: &str) -> Vec<&'v Value> {
    items(at(decls, side))
        .iter()
        .flat_map(|m| items(at(m, "systems")).iter())
        .collect()
}

/// What the scripted engine does and remembers: the keys pushed and popped, the
/// reports made, whether the context is on, and how the next push is answered
/// (`None`: ok; `Some(case)`: refused with the `context-error` case).
#[derive(Default)]
struct Engine {
    pushed: Vec<String>,
    popped: Vec<String>,
    asked: Vec<String>,
    reported: Vec<String>,
    on: bool,
    refuse: Option<u8>,
}

/// `context-error`'s case `name`, in the WIT's order (`manifold:input/input`).
fn case_of(name: &str) -> u8 {
    let order = [
        "unknown-context",
        "not-owner",
        "wrong-band",
        "not-game-module",
        "wrong-side",
        "outside-system",
    ];
    order.iter().position(|c| *c == name).unwrap() as u8
}

fn host(
    decls: &Value,
    engine: &Rc<RefCell<Engine>>,
    tick: &Rc<RefCell<Vec<u8>>>,
    backend: &Backend,
) -> Scripted {
    let res = &backend.bundle.description.resources;
    let (me_id, catalog_id, states_id) = (
        res["local_player"].type_id,
        res["action_catalog"].type_id,
        res["action_states"].type_id,
    );
    let mut h = Scripted::new();
    fresh(&mut h, decls, 4, true);
    let t = Rc::clone(tick);
    h.on(READ, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let id = args[1].i64() as u64;
        let bytes = if id == me_id {
            local_player()
        } else if id == catalog_id {
            catalog(&["other:thing", "game:shop"])
        } else if id == states_id {
            t.borrow().clone()
        } else {
            panic!("read resource {id}")
        };
        cx.list_at(rp, 1, 4, &bytes);
        Ok(vec![])
    });
    h.on(QUERY, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let p = cx.alloc(&4u64.to_le_bytes());
        cx.u32(rp, p);
        cx.u32(rp + 4, 1);
        Ok(vec![])
    });
    let e = Rc::clone(engine);
    h.on(PUSH, move |cx, args| {
        let key = String::from_utf8(cx.bytes(args[0], args[1])).unwrap();
        let rp = args[2].i32() as u32;
        let mut e = e.borrow_mut();
        e.pushed.push(key);
        match e.refuse {
            None => cx.u8(rp, 0),
            Some(case) => {
                cx.u8(rp, 1);
                cx.u8(rp + 1, case);
            }
        }
        Ok(vec![])
    });
    let e = Rc::clone(engine);
    h.on(POP, move |cx, args| {
        let key = String::from_utf8(cx.bytes(args[0], args[1])).unwrap();
        e.borrow_mut().popped.push(key);
        Ok(vec![])
    });
    let e = Rc::clone(engine);
    h.on(ACTIVE, move |cx, args| {
        let key = String::from_utf8(cx.bytes(args[0], args[1])).unwrap();
        let mut e = e.borrow_mut();
        e.asked.push(key);
        Ok(vec![Val::I32(i32::from(e.on))])
    });
    let e = Rc::clone(engine);
    h.on(REPORT, move |cx, args| {
        let said = String::from_utf8(cx.bytes(args[0], args[1])).unwrap();
        e.borrow_mut().reported.push(said);
        Ok(vec![])
    });
    h
}

fn start(run: &mut Run<'_>) {
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + 16);
    run.m.mem.write(AT, &[1, 1]).unwrap();
    run.call("patina.export.start", &[Val::I32(AT as i32), Val::I32(2)])
        .unwrap();
}

/// One run of client system `k`, and the engine's drop of the call's heap after.
fn system(run: &mut Run<'_>, k: i32) {
    run.call("patina.export.run_system", &[Val::I32(k), Val::I32(1)])
        .unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

/// A press of the shop key (handle 1) at input tick `n`, after a tick with none.
fn press(run: &mut Run<'_>, tick: &Rc<RefCell<Vec<u8>>>, n: u64) {
    *tick.borrow_mut() = states(2 * n, 0, 0);
    system(run, 0);
    *tick.borrow_mut() = states(2 * n + 1, 0b10, 0b10);
    system(run, 0);
}

#[test]
fn a_press_switches_the_context_by_its_key() {
    let Some(backend) = backend() else { return };
    let linked = linked(build_with(
        &backend,
        &[("builder.pta", BUILDER)],
        input_assets(),
    ));
    let decls = declared(&backend, &linked);
    let names: Vec<&str> = systems_of(&decls, "client")
        .iter()
        .map(|s| text(at(s, "name")))
        .collect();
    assert_eq!(names, ["patina_input"]);
    let engine: Rc<RefCell<Engine>> = Rc::default();
    let tick = Rc::new(RefCell::new(states(1, 0, 0)));
    let h = host(&decls, &engine, &tick, &backend);
    let mut run = Run::new(&linked, h);
    start(&mut run);
    system(&mut run, 0);
    assert_eq!(counts(&mut run), [0, 0], "nothing pressed");
    assert!(engine.borrow().asked.is_empty());

    // Off: the press enters it, by its key.
    press(&mut run, &tick, 1);
    {
        let e = engine.borrow();
        assert_eq!(e.asked, ["game:placing"]);
        assert_eq!(e.pushed, ["game:placing"]);
        assert!(e.popped.is_empty());
        assert!(e.reported.is_empty(), "{:?}", e.reported);
    }
    assert_eq!(counts(&mut run), [1, 0]);

    // On: the next press leaves it.
    engine.borrow_mut().on = true;
    press(&mut run, &tick, 2);
    {
        let e = engine.borrow();
        assert_eq!(e.asked, ["game:placing", "game:placing"]);
        assert_eq!(e.pushed, ["game:placing"]);
        assert_eq!(e.popped, ["game:placing"]);
    }
    assert_eq!(counts(&mut run), [2, 1]);
}

/// `enter`, `leave` and `in` act on this machine's input whichever entity's `input`
/// they are called on: a frame on another entity (5, not the local player's body 4)
/// enters the context through that entity's `input`, asks about it, and leaves it,
/// each the same call, with the context's key, that `me.input`'s makes.
const OTHERS: &str = "component Hook {
    sync var n = 0
}

client component Builder {
    needs hook: Hook
    var step = 0
    var on_seen = 0

    on frame {
        if entity == me { return }
        step += 1
        if step == 1 {
            entity.input.enter(@game:placing)
        } else if step == 2 {
            if entity.input.in(@game:placing) { on_seen = 1 }
            entity.input.leave(@game:placing)
        }
    }
}
";

#[test]
fn another_entitys_input_switches_this_machines_context() {
    let Some(backend) = backend() else { return };
    let linked = linked(build_with(
        &backend,
        &[("builder.pta", OTHERS)],
        input_assets(),
    ));
    let decls = declared(&backend, &linked);
    let frame = system_named(&decls, "patina_frame");
    let engine: Rc<RefCell<Engine>> = Rc::default();
    let tick = Rc::new(RefCell::new(states(1, 0, 0)));
    let mut h = host(&decls, &engine, &tick, &backend);
    // Entity 5, another than the local player's body, carries the builder too.
    fresh(&mut h, &decls, 5, true);
    h.on(QUERY, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let mut ids = 4u64.to_le_bytes().to_vec();
        ids.extend(5u64.to_le_bytes());
        let p = cx.alloc(&ids);
        cx.u32(rp, p);
        cx.u32(rp + 4, 2);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    start(&mut run);
    system(&mut run, frame);
    {
        let e = engine.borrow();
        assert_eq!(
            e.pushed,
            ["game:placing"],
            "entered through entity 5's input"
        );
        assert!(e.popped.is_empty() && e.asked.is_empty());
    }
    engine.borrow_mut().on = true;
    system(&mut run, frame);
    {
        let e = engine.borrow();
        assert_eq!(e.asked, ["game:placing"], "asked on this machine");
        assert_eq!(e.popped, ["game:placing"], "and left");
        assert_eq!(e.pushed, ["game:placing"]);
        assert!(e.reported.is_empty(), "{:?}", e.reported);
    }
    let bytes = &run.host().parts[&(5, part("builder--client"))];
    assert_eq!(
        bytes.as_slice(),
        [4, 2],
        "entity 5's frames: step 2, the context seen on"
    );
    let mine = &run.host().parts[&(4, part("builder--client"))];
    assert_eq!(mine.as_slice(), [0, 0], "the body's own frames did nothing");
}

/// Each way the engine refuses a push: the reason in the script log, with the
/// context's key and the engine's name for the case, and the handler ends at the
/// call (`after` isn't counted). The next press runs as before.
#[test]
fn a_refused_push_says_why_and_ends_the_handler() {
    let Some(backend) = backend() else { return };
    let linked = linked(build_with(
        &backend,
        &[("builder.pta", BUILDER)],
        input_assets(),
    ));
    let decls = declared(&backend, &linked);
    let refusals = [
        (
            "unknown-context",
            "the input context `game:placing` wasn't entered: the engine refused it (unknown-context): no mod declares it (`data/declarations/contexts.ron`)",
        ),
        (
            "not-owner",
            "the input context `game:placing` wasn't entered: the engine refused it (not-owner): it is another mod's, and a mod enters only its own",
        ),
        (
            "wrong-band",
            "the input context `game:placing` wasn't entered: the engine refused it (wrong-band): it is a base context, which only the game's data sets",
        ),
    ];
    let engine: Rc<RefCell<Engine>> = Rc::default();
    let tick = Rc::new(RefCell::new(states(1, 0, 0)));
    let h = host(&decls, &engine, &tick, &backend);
    let mut run = Run::new(&linked, h);
    start(&mut run);
    system(&mut run, 0);
    let mut n = 1;
    for (case, said) in refusals {
        engine.borrow_mut().refuse = Some(case_of(case));
        press(&mut run, &tick, n);
        n += 1;
        let e = engine.borrow();
        assert_eq!(e.reported.last().map(String::as_str), Some(said), "{case}");
        assert_eq!(e.reported.len(), n as usize - 1, "one report a refusal");
        drop(e);
        assert_eq!(
            counts(&mut run),
            [0, 0],
            "{case}: the handler ended at the call"
        );
    }
    // Accepted again: counted.
    engine.borrow_mut().refuse = None;
    press(&mut run, &tick, n);
    assert_eq!(counts(&mut run), [1, 0]);
    assert_eq!(engine.borrow().reported.len(), 3);
}

/// The three are client code's: server code, which has `entity.input` too, is
/// refused each (P0860).
#[test]
fn server_code_switches_no_context() {
    let Some(backend) = backend() else { return };
    for call in [
        "other.input.enter(@game:placing)",
        "other.input.leave(@game:placing)",
        "seen = other.input.in(@game:placing)",
    ] {
        let src = format!(
            "component Shop {{\n    var seen = false\n    on use(other) {{\n        {call}\n    }}\n}}\n"
        );
        let b = build_with(&backend, &[("shop.pta", &src)], input_assets());
        let (code, msg) = first_error(&b);
        assert_eq!(code, "P0860", "{call}: {msg}");
        assert!(
            msg.contains("the input of the player's own machine"),
            "{msg}"
        );
    }
}

/// A context is checked against the mod's data, as an action is: one no
/// `contexts.ron` declares is P0601.
#[test]
fn a_context_the_data_does_not_declare_is_refused() {
    let Some(backend) = backend() else { return };
    let src = BUILDER.replace(
        "me.input.enter(@game:placing)",
        "me.input.enter(@game:aiming)",
    );
    let b = build_with(&backend, &[("builder.pta", &src)], input_assets());
    let (code, msg) = first_error(&b);
    assert_eq!(code, "P0601", "{msg}");
    assert!(msg.contains("game:aiming"), "{msg}");
}

fn errors(backend: &Arc<Backend>, src: &str) -> Vec<(String, String)> {
    build_with(backend, &[("p.pta", src)], input_assets())
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code.to_string(), d.message.clone()))
        .collect()
}

/// An engine without input contexts (`input_contexts`, and the three members): a
/// mod that switches one isn't built, and says why; one that doesn't builds.
#[test]
fn an_engine_without_contexts_builds_no_mod_that_switches_one() {
    let Some(engine) = engine() else { return };
    let mut bundle = HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
    bundle
        .description
        .features
        .insert("input_contexts".into(), false);
    let input = bundle
        .description
        .types
        .get_mut("Input")
        .expect("the host's Input");
    for m in ["push_context", "pop_context", "context_active"] {
        assert!(
            input.members.remove(m).is_some(),
            "this engine has `Input.{m}`"
        );
    }
    let backend = Arc::new(Backend::new(bundle).expect("a backend"));
    let said = errors(&backend, BUILDER);
    assert_eq!(said.len(), 1, "{said:#?}");
    assert!(
        said[0].1.contains(
            "this engine gives client code no input contexts (`input_contexts`): `me.input.enter`, `leave` and `in` aren't built against it"
        ),
        "{said:#?}"
    );
    let plain = BUILDER
        .replace("me.input.in(@game:placing)", "me.input.held(@game:shop)")
        .replace("me.input.leave(@game:placing)", "")
        .replace("me.input.enter(@game:placing)", "");
    linked(build_with(&backend, &[("p.pta", &plain)], input_assets()));
}

// ---- Rumble ---------------------------------------------------------------------------

const RUMBLER: &str = "component Hook {
    sync var n = 0
}

client component Rumbler {
    needs hook: Hook
    var k = 0

    on press(@game:shop) {
        k += 1
        if k == 1 {
            me.rumble(low: 0.5, high: 2.0, for: 0.25s)
        } else if k == 2 {
            me.rumble(low: -1.0, high: 0.75, for: 100s)
        } else {
            me.rumble(low: 1.0, high: 1.0, for: 0s)
        }
    }
}
";

/// `play-haptic` of a `rumble`: the strengths held to 0..1, the time in
/// milliseconds held to a `u16`'s 65,535; a time of none plays nothing.
#[test]
fn a_rumble_is_held_to_what_the_engine_takes() {
    let Some(backend) = backend() else { return };
    let linked = linked(build_with(
        &backend,
        &[("rumbler.pta", RUMBLER)],
        input_assets(),
    ));
    let decls = declared(&backend, &linked);
    let engine: Rc<RefCell<Engine>> = Rc::default();
    let tick = Rc::new(RefCell::new(states(1, 0, 0)));
    let mut h = host(&decls, &engine, &tick, &backend);
    // Every host today: it can't.
    h.on(HAPTIC, |_, _| Ok(vec![Val::I32(0)]));
    let mut run = Run::new(&linked, h);
    start(&mut run);
    system(&mut run, 0);
    for n in 1..=3 {
        press(&mut run, &tick, n);
    }
    let rumble = 0; // `haptic-effect`'s `rumble`, its first case
    let asked: Vec<Vec<Val>> = run
        .host()
        .asked(HAPTIC)
        .iter()
        .map(|a| a.args.clone())
        .collect();
    assert_eq!(
        asked,
        [
            vec![
                Val::I32(rumble),
                Val::F32(0.5),
                Val::F32(1.0),
                Val::I32(250)
            ],
            vec![
                Val::I32(rumble),
                Val::F32(0.0),
                Val::F32(0.75),
                Val::I32(65535)
            ],
        ]
    );
}

/// Server code doesn't rumble (P0860).
#[test]
fn server_code_does_not_rumble() {
    let Some(backend) = backend() else { return };
    let src = "component Shop {\n    on use(other) {\n        for p in world.players {
            p.rumble(low: 1.0, high: 1.0, for: 1s)
        }
    }
}
";
    let b = build_with(&backend, &[("shop.pta", src)], input_assets());
    let (code, msg) = first_error(&b);
    assert_eq!(code, "P0860", "{msg}");
}
// ---- What the player would use --------------------------------------------------------

const USE: &str = "manifold:input/input#use-target";

/// What the engine says the crosshair would use: its prompt, its action, the ticks
/// it must be held and a hold's progress.
#[derive(Clone, Copy)]
struct Target {
    prompt: &'static str,
    action: &'static str,
    ticks: u16,
    hold: Option<f32>,
}

/// A client's host with entity 4 in view, the local player and what the crosshair
/// would use now.
fn use_host(decls: &Value, backend: &Backend, target: &Rc<RefCell<Option<Target>>>) -> Scripted {
    let me_id = backend.bundle.description.resources["local_player"].type_id;
    let mut h = Scripted::new();
    fresh(&mut h, decls, 4, true);
    h.on(READ, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let id = args[1].i64() as u64;
        assert_eq!(id, me_id, "read resource {id}");
        cx.list_at(rp, 1, 4, &local_player());
        Ok(vec![])
    });
    h.on(QUERY, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let p = cx.alloc(&4u64.to_le_bytes());
        cx.u32(rp, p);
        cx.u32(rp + 4, 1);
        Ok(vec![])
    });
    // `option<use-view>`: whether at 0, the record at 4 (the prompt at 0, the
    // volume at 8, the action at 12, the hold ticks at 20, the hold at 24 and its
    // progress at 28), as the canonical ABI lays it out.
    let t = Rc::clone(target);
    h.on(USE, move |cx, args| {
        let rp = args[0].i32() as u32;
        match *t.borrow() {
            None => cx.u8(rp, 0),
            Some(t) => {
                cx.u8(rp, 1);
                let p = cx.alloc(t.prompt.as_bytes());
                cx.u32(rp + 4, p);
                cx.u32(rp + 8, t.prompt.len() as u32);
                cx.u8(rp + 12, 3);
                let a = cx.alloc(t.action.as_bytes());
                cx.u32(rp + 16, a);
                cx.u32(rp + 20, t.action.len() as u32);
                cx.u32(rp + 24, u32::from(t.ticks) | 0xabcd_0000);
                match t.hold {
                    Some(x) => {
                        cx.u8(rp + 28, 1);
                        cx.u32(rp + 32, x.to_bits());
                    }
                    None => cx.u8(rp + 28, 0),
                }
            }
        }
        Ok(vec![])
    });
    h
}

/// The client system named `name`'s index.
fn system_named(decls: &Value, name: &str) -> i32 {
    systems_of(decls, "client")
        .iter()
        .position(|s| text(at(s, "name")) == name)
        .unwrap_or_else(|| panic!("no client system `{name}`")) as i32
}

/// The proposal's prompt, with what else a HUD reads.
const PROMPT: &str = "component Hook {
    sync var n = 0
}

client component Prompt {
    needs hook: Hook
    var words = \"\"
    var progress = 0.0
    var hold = false
    var shop = false
    var seen = 0

    on frame {
        if let use = me.would_use {
            words = use.prompt
            progress = use.hold ?? -1.0
            hold = use.needs_hold
            shop = use.action == @game:shop
            seen += 1
        } else {
            words = \"\"
            progress = -2.0
        }
    }
}
";

/// `me.would_use` each frame, as the engine answers: its prompt as written, a hold
/// needed when its ticks are above 0 (the `u16`'s bytes alone), its progress while
/// one is under way, the action an `Action`; none with nothing to use.
#[test]
fn what_the_player_would_use_is_read_as_the_engine_gives_it() {
    let Some(backend) = backend() else { return };
    let linked = linked(build_with(
        &backend,
        &[("prompt.pta", PROMPT)],
        input_assets(),
    ));
    let decls = declared(&backend, &linked);
    let target: Rc<RefCell<Option<Target>>> = Rc::default();
    let h = use_host(&decls, &backend, &target);
    let mut run = Run::new(&linked, h);
    start(&mut run);
    let frame = system_named(&decls, "patina_frame");
    let vars = |run: &mut Run<'_>| run.host().parts[&(4, part("prompt--client"))].clone();

    *target.borrow_mut() = Some(Target {
        prompt: "game.gate.open",
        action: "game:shop",
        ticks: 20,
        hold: Some(0.25),
    });
    system(&mut run, frame);
    let want = Bytes::default()
        .text("game.gate.open")
        .float(0.25)
        .byte(1)
        .byte(1)
        .int(1)
        .done();
    assert_eq!(vars(&mut run), want, "a hold under way");

    *target.borrow_mut() = Some(Target {
        prompt: "Talk",
        action: "other:thing",
        ticks: 0,
        hold: None,
    });
    system(&mut run, frame);
    let want = Bytes::default()
        .text("Talk")
        .float(-1.0)
        .byte(0)
        .byte(0)
        .int(2)
        .done();
    assert_eq!(vars(&mut run), want, "a press, another action");

    *target.borrow_mut() = None;
    system(&mut run, frame);
    let want = Bytes::default()
        .text("")
        .float(-2.0)
        .byte(0)
        .byte(0)
        .int(2)
        .done();
    assert_eq!(vars(&mut run), want, "nothing to use");
    assert_eq!(run.host().asked(USE).len(), 3, "one call a frame");
}

/// An engine without `use_target` (the feature and the member): a mod that reads
/// `me.would_use` isn't built, and says why; one that doesn't builds.
#[test]
fn an_engine_without_use_target_builds_no_mod_that_reads_it() {
    let Some(engine) = engine() else { return };
    let mut bundle = HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
    bundle
        .description
        .features
        .insert("use_target".into(), false);
    let input = bundle
        .description
        .types
        .get_mut("Input")
        .expect("the host's Input");
    assert!(input.members.remove("use_target").is_some());
    let backend = Arc::new(Backend::new(bundle).expect("a backend"));
    let said = errors(&backend, PROMPT);
    assert_eq!(said.len(), 1, "{said:#?}");
    assert!(
        said[0].1.contains(
            "this engine tells client code nothing of what the player would use (`use_target`): `me.would_use` isn't built against it"
        ),
        "{said:#?}"
    );
    linked(build_with(&backend, &[("p.pta", BUILDER)], input_assets()));
}

// ---- The player's device ---------------------------------------------------------------

/// `manifold:input_device_view` as the engine's `InputDeviceView`, encoded by the
/// engine's description of it (the menu mode and the bindings' generation, which
/// client code doesn't read, not zero).
fn device_view(backend: &Backend, prompt: u8, family: Option<u8>) -> Vec<u8> {
    patina_host::value::encode_payload(
        &backend.bundle.schemas,
        "input-device",
        &Value::record([
            ("prompt_device", Value::Uint(u64::from(prompt))),
            ("ui_mode", Value::Uint(1)),
            (
                "family",
                family.map_or(Value::none(), |f| Value::some(Value::Uint(u64::from(f)))),
            ),
            ("bindings_generation", Value::Uint(300)),
        ]),
    )
    .expect("the engine's `input-device` encodes")
}

/// A client's host with entity 4 in view, the local player and the device view as it
/// is now (none: not refreshed yet).
fn device_host(
    decls: &Value,
    backend: &Backend,
    device: &Rc<RefCell<Option<Vec<u8>>>>,
) -> Scripted {
    let res = &backend.bundle.description.resources;
    let (me_id, device_id) = (res["local_player"].type_id, res["input_device"].type_id);
    let mut h = Scripted::new();
    fresh(&mut h, decls, 4, true);
    let d = Rc::clone(device);
    h.on(READ, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let id = args[1].i64() as u64;
        if id == me_id {
            cx.list_at(rp, 1, 4, &local_player());
        } else if id == device_id {
            match &*d.borrow() {
                Some(bytes) => cx.list_at(rp, 1, 4, bytes),
                None => cx.u8(rp, 0),
            }
        } else {
            panic!("read resource {id}")
        }
        Ok(vec![])
    });
    h.on(QUERY, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let p = cx.alloc(&4u64.to_le_bytes());
        cx.u32(rp, p);
        cx.u32(rp + 4, 1);
        Ok(vec![])
    });
    h
}

/// The device's reads, `on device_changed` and the event's handler, beside what a
/// HUD keeps: `device` and `pad` as numbers (-1 none), `changes` heard, `last` the
/// device a change was to, `frames` the frames read and `at` how many there were
/// when the last change was heard.
const PAD: &str = "component Hook {
    sync var n = 0
}

client component Pad {
    needs hook: Hook
    var device = -1
    var pad = -1
    var changes = 0
    var last = -1
    var frames = 0
    var at = -1

    on device_changed(to: Device) {
        changes += 1
        at = frames
        if to == .gamepad {
            last = 1
        } else if to == .touch {
            last = 2
        } else {
            last = 0
        }
    }

    on frame {
        let d = me.device
        frames += 1
        if d == .gamepad {
            device = 1
        } else if d == .touch {
            device = 2
        } else {
            device = 0
        }
        if let g = me.gamepad {
            if g == .xbox {
                pad = 0
            } else if g == .playstation {
                pad = 1
            } else if g == .other {
                pad = 8
            } else {
                pad = 5
            }
        } else {
            pad = -1
        }
    }
}
";

/// The pad's client vars on entity 4, in order.
fn pad_vars(run: &mut Run<'_>) -> Vec<i64> {
    let bytes = &run.host().parts[&(4, part("pad--client"))];
    let mut at = 0;
    let mut ints = Vec::new();
    for _ in 0..6 {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let b = bytes[at];
            at += 1;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                break;
            }
            shift += 7;
        }
        ints.push(((v >> 1) as i64) ^ -((v & 1) as i64));
    }
    ints
}

/// `me.device` and `me.gamepad` from the view's bytes, and `on device_changed(to:)`
/// heard once on each frame the device differs from the frame before: not on the
/// first frame it is seen, not while there is no view, not when only the pad
/// changes, and before that frame's `on frame`. Before the view's first refresh the
/// frame ends at the first read. A number past the cases, from a newer engine,
/// reads as the keyboard and mouse, and a family past them as `other`.
#[test]
fn the_device_is_read_and_its_change_heard_once() {
    let Some(backend) = backend() else { return };
    let linked = linked(build_with(&backend, &[("pad.pta", PAD)], input_assets()));
    let decls = declared(&backend, &linked);
    let frame = system_named(&decls, "patina_frame");
    let device_id = backend.bundle.description.resources["input_device"].type_id;
    let reads = read_set_of(&decls, "patina_frame");
    assert!(reads.contains(&device_id), "{reads:?}");
    let device: Rc<RefCell<Option<Vec<u8>>>> = Rc::default();
    let h = device_host(&decls, &backend, &device);
    let mut run = Run::new(&linked, h);
    start(&mut run);
    let show = |run: &mut Run<'_>, now: Option<(u8, Option<u8>)>| {
        *device.borrow_mut() = now.map(|(p, f)| device_view(&backend, p, f));
        system(run, frame);
        pad_vars(run)
    };
    // [device, pad, changes, last, frames, at]
    assert_eq!(
        show(&mut run, None),
        [-1, -1, 0, -1, 0, -1],
        "no view: the frame ends"
    );
    assert_eq!(
        show(&mut run, Some((0, None))),
        [0, -1, 0, -1, 1, -1],
        "first seen: no change"
    );
    assert_eq!(show(&mut run, Some((0, None))), [0, -1, 0, -1, 2, -1]);
    assert_eq!(
        show(&mut run, Some((1, Some(1)))),
        [1, 1, 1, 1, 3, 2],
        "to a gamepad, heard before the frame"
    );
    assert_eq!(
        show(&mut run, Some((1, Some(0)))),
        [1, 0, 1, 1, 4, 2],
        "another pad: no change of device"
    );
    assert_eq!(
        show(&mut run, None),
        [1, 0, 1, 1, 4, 2],
        "no view: nothing heard, the frame ends"
    );
    assert_eq!(
        show(&mut run, Some((2, None))),
        [2, -1, 2, 2, 5, 4],
        "to touch"
    );
    assert_eq!(
        show(&mut run, Some((9, Some(20)))),
        [0, 8, 3, 0, 6, 5],
        "past the cases: the keyboard and mouse, the pad `other`"
    );
    assert_eq!(
        show(&mut run, Some((0, Some(8)))),
        [0, 8, 3, 0, 7, 5],
        "the same device: nothing heard"
    );
}

/// `on device_changed` isn't heard across a reload: the device last seen is kept in
/// a global of the module, and a reload is a new instance of it, whose global starts
/// over. The player switches to a pad while their machine reloads the mod's code: the
/// new code's first frame reads the pad and hears no change (its client vars, which
/// the engine keeps across the reload, still say one change); its next change is
/// heard.
#[test]
fn a_device_change_is_not_heard_across_a_reload() {
    let Some(backend) = backend() else { return };
    let linked = linked(build_with(&backend, &[("pad.pta", PAD)], input_assets()));
    let decls = declared(&backend, &linked);
    let frame = system_named(&decls, "patina_frame");
    let device: Rc<RefCell<Option<Vec<u8>>>> = Rc::default();
    let show = |run: &mut Run<'_>, now: (u8, Option<u8>)| {
        *device.borrow_mut() = Some(device_view(&backend, now.0, now.1));
        system(run, frame);
        pad_vars(run)
    };
    let mut run = Run::new(&linked, device_host(&decls, &backend, &device));
    start(&mut run);
    // [device, pad, changes, last, frames, at]
    assert_eq!(show(&mut run, (0, None)), [0, -1, 0, -1, 1, -1]);
    assert_eq!(
        show(&mut run, (2, None)),
        [2, -1, 1, 2, 2, 1],
        "to touch, heard"
    );
    assert_eq!(show(&mut run, (2, None)), [2, -1, 1, 2, 3, 1]);

    // The reload: the same code in a new instance, the client vars the engine kept.
    let kept = run.host().parts.clone();
    let mut h = device_host(&decls, &backend, &device);
    h.parts = kept;
    let mut run = Run::new(&linked, h);
    start(&mut run);
    assert_eq!(
        show(&mut run, (1, Some(1))),
        [1, 1, 1, 2, 4, 1],
        "the new code's first frame reads the pad and hears nothing"
    );
    assert_eq!(
        show(&mut run, (0, None)),
        [0, -1, 2, 0, 5, 4],
        "the next change is heard"
    );
}

/// A notice is translated as a `tell` is: `me.notify` hands the engine the text's
/// message, the same bytes a server's `tell` of the same text hands it (the mod's
/// catalog key and its arguments), which each reader's machine puts in their own
/// language [TIER-2 A3].
const NOTICE: &str = "component Lamps {
    sync var lit = 3

    on use(by: Player) {
        by.tell(\"{lit} lamps are lit\")
    }
}

client component Shown {
    needs lamps: Lamps
    var noticed = 0

    on frame {
        if entity == me && noticed == 0 {
            let lit = lamps.lit
            me.notify(\"{lit} lamps are lit\", level: .info)
            noticed = 1
        }
    }
}
";

#[test]
fn a_notice_is_the_message_a_tell_of_its_text_is() {
    let Some(backend) = backend() else { return };
    let linked = linked(build_with(
        &backend,
        &[("lamps.pta", NOTICE)],
        input_assets(),
    ));
    let decls = declared(&backend, &linked);
    // A message of the mod's catalog among a call's arguments.
    fn message(cx: &mut patina_interp::scripted::Cx<'_>, args: &[Val]) -> Vec<u8> {
        args.windows(2)
            .filter(|w| matches!((&w[0], &w[1]), (Val::I32(p), Val::I32(n)) if *p > 0 && *n > 6))
            .map(|w| cx.bytes(w[0], w[1]).to_vec())
            .find(|b| b.get(1..6) == Some(b"game.".as_slice()))
            .expect("a message of the mod's catalog")
    }

    // The server's tell.
    let mut h = Scripted::new();
    h.server = true;
    fresh(&mut h, &decls, 4, false);
    players_mocks(&mut h, &backend, || {
        vec![Connected {
            peer: 9,
            high: 1,
            low: 2,
            body: Some((5, 50)),
        }]
    });
    let told: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let keep = Rc::clone(&told);
    h.on("manifold:entity/messages#tell", move |cx, args| {
        keep.borrow_mut().push(message(cx, args));
        let rp = args.last().unwrap().i32() as u32;
        cx.u8(rp, 0);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Lamps", "use", (4, 40), (5, 50)).unwrap();
    let told = told.borrow().clone();
    assert_eq!(told.len(), 1, "told once");

    // The player's machine's notice.
    let res = &backend.bundle.description.resources;
    let me_id = res["local_player"].type_id;
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    h.on(READ, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        assert_eq!(args[1].i64() as u64, me_id, "only the local player is read");
        cx.list_at(rp, 1, 4, &local_player());
        Ok(vec![])
    });
    h.on(QUERY, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let p = cx.alloc(&4u64.to_le_bytes());
        cx.u32(rp, p);
        cx.u32(rp + 4, 1);
        Ok(vec![])
    });
    let noticed: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let keep = Rc::clone(&noticed);
    h.on("manifold:ui/client-ui#notify-bytes", move |cx, args| {
        keep.borrow_mut().push(message(cx, args));
        Ok(vec![Val::I32(1)])
    });
    let mut run = Run::new(&linked, h);
    start(&mut run);
    system(&mut run, system_named(&decls, "patina_frame"));
    let noticed = noticed.borrow().clone();
    assert_eq!(noticed.len(), 1, "noticed once");
    assert_eq!(
        noticed[0], told[0],
        "the notice is the message the tell is: its key and its arguments"
    );
}

/// The read set a client system declares.
fn read_set_of(decls: &Value, name: &str) -> Vec<u64> {
    let s = systems_of(decls, "client")
        .into_iter()
        .find(|s| text(at(s, "name")) == name)
        .unwrap_or_else(|| panic!("no client system `{name}`"));
    items(at(s, "read_set")).iter().map(uint).collect()
}

/// All three are client code's: server code is refused each (P0860), and a server
/// component's `on device_changed` (P0852).
#[test]
fn server_code_reads_no_use_and_no_device() {
    let Some(backend) = backend() else { return };
    for read in [
        "p.would_use == none",
        "p.device == .touch",
        "p.gamepad == none",
    ] {
        let src = format!(
            "component Shop {{\n    var seen = false\n    on use(other) {{\n        for p in world.players {{\n            seen = {read}\n        }}\n    }}\n}}\n"
        );
        let b = build_with(&backend, &[("shop.pta", &src)], input_assets());
        let (code, msg) = first_error(&b);
        assert_eq!(code, "P0860", "{read}: {msg}");
        assert!(
            msg.contains("the input of the player's own machine"),
            "{msg}"
        );
    }
    let src = "component Shop {\n    var n = 0\n    on device_changed(to: Device) {\n        n += 1\n    }\n}\n";
    let b = build_with(&backend, &[("shop.pta", src)], input_assets());
    let (code, msg) = first_error(&b);
    assert_eq!(code, "P0852", "{msg}");
    assert!(msg.contains("`device_changed` is client code's"), "{msg}");
}

/// An engine that publishes no device view: a mod that reads the device isn't
/// built, and says why; one that doesn't builds.
#[test]
fn an_engine_without_the_device_view_builds_no_mod_that_reads_it() {
    let Some(engine) = engine() else { return };
    let mut bundle = HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
    assert!(
        bundle
            .description
            .resources
            .remove("input_device")
            .is_some()
    );
    let backend = Arc::new(Backend::new(bundle).expect("a backend"));
    let said = errors(&backend, PAD);
    assert_eq!(said.len(), 1, "{said:#?}");
    assert!(
        said[0].1.contains(
            "this engine tells client code no device (`resources.input_device`): `me.device`, `me.gamepad` and `on device_changed` aren't built against it"
        ),
        "{said:#?}"
    );
    linked(build_with(&backend, &[("p.pta", PROMPT)], input_assets()));
}
