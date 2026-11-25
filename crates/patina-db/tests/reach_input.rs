//! Tier 1: input contexts from client code (`~/Documents/circuit-td/TIER-1.md`
//! section 2; the owner's decision of 2026-11-24: contexts stay data, code only
//! switches them). `me.input.enter(@game:placing)` is the engine's
//! `input.push-context`, `leave` its `pop-context` and `in` its `context-active`,
//! each with the context's key; a context is named as an asset the mod's
//! `data/declarations/contexts.ron` declares. A refused push is reported in this
//! machine's script log with the engine's reason and ends the handler, as a fault
//! does. Server code is refused all three (P0860), and an engine without them
//! builds no mod that uses them. `me.rumble(…)` is `input.play-haptic`, held to what
//! the engine takes. Fails without an engine.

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
        .kinds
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
