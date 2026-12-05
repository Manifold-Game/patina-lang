//! Decided rules of "Networking and UI" (docs/decisions.md) for client code, built
//! through every stage against Manifold's real host bundle and run on a scripted host
//! (`patina_interp::scripted`). Fails without an engine.
//!
//! - a client press of a Simulation action is heard as a Local one is [P1, P6];
//! - another entity's input reads nothing held in client code;
//! - a `play_cue` in a function client code shares with the server is the server's
//!   sound (P0854 at the call), and a client component's own function plays here;
//! - a shape's width is held to 0.5 to 64, and a frame's labels past 128 are left out;
//! - the Nintendo pads' families are named plainly;
//! - a request's string is at most 256 bytes.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_host::Value;
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::Backend;
use patina_sema::Assets;
use review_backend_support::*;

const READ: &str = "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-resource";
const QUERY: &str = "manifold:ecs/resource-bundle#[method]resource-bundle-handle.query-entities";

/// A Simulation button, then a Local one: view handles 0 and 1.
const ACTIONS: &str = r#"[
    (key: "game:charge", kind: Button, scope: Simulation),
    (key: "game:zoom", kind: Button, scope: Local),
]"#;

fn input_assets() -> Assets {
    let mut a = assets();
    patina_manifold::assets::add_data_file(&mut a, "data/declarations/actions.ron", ACTIONS);
    a
}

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
/// bytes, a bit per handle), no press counts, and no values.
fn states(tick: u64, held: u8, pressed: u8, released: u8) -> Vec<u8> {
    let mut b = Vec::new();
    varint(tick, &mut b);
    for bits in [held, pressed, released] {
        varint(1, &mut b);
        b.push(bits);
    }
    varint(0, &mut b);
    varint(0, &mut b);
    b
}

/// The first `n` ints of a client part on `entity`.
fn ints_of(run: &mut Run<'_>, entity: u64, local: &str, n: usize) -> Vec<i64> {
    let bytes = &run.host().parts[&(entity, part(local))];
    let mut at = 0;
    let mut out = Vec::new();
    for _ in 0..n {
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
        out.push(((v >> 1) as i64) ^ -((v & 1) as i64));
    }
    out
}

/// The engine's start of the client instance.
fn start(run: &mut Run<'_>) {
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + 16);
    run.m.mem.write(AT, &[1, 1]).unwrap();
    run.call("patina.export.start", &[Val::I32(AT as i32), Val::I32(2)])
        .unwrap();
}

/// The client system named `name`'s index.
fn system_named(decls: &Value, name: &str) -> i32 {
    items(at(decls, "client"))
        .iter()
        .flat_map(|m| items(at(m, "systems")).iter())
        .position(|s| text(at(s, "name")) == name)
        .unwrap_or_else(|| panic!("no client system `{name}`")) as i32
}

/// One run of client system `k`, and the engine's drop of the call's heap after.
fn system(run: &mut Run<'_>, k: i32) {
    run.call("patina.export.run_system", &[Val::I32(k), Val::I32(1)])
        .unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

/// A client's host where `carriers` are in view, the local player's body is 4, and
/// the action states are `view`'s.
fn input_host(
    decls: &Value,
    backend: &Backend,
    carriers: Vec<u64>,
    view: &Rc<RefCell<Vec<u8>>>,
) -> Scripted {
    let res = &backend.bundle.description.resources;
    let (me_id, catalog_id, states_id) = (
        res["local_player"].type_id,
        res["action_catalog"].type_id,
        res["action_states"].type_id,
    );
    let mut h = Scripted::new();
    for e in &carriers {
        fresh(&mut h, decls, *e, true);
    }
    let now = Rc::clone(view);
    h.on(READ, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let id = args[1].i64() as u64;
        let bytes = match id {
            _ if id == me_id => local_player(),
            _ if id == catalog_id => catalog(&["game:charge", "game:zoom"]),
            _ if id == states_id => now.borrow().clone(),
            other => panic!("read resource {other}"),
        };
        cx.list_at(rp, 1, 4, &bytes);
        Ok(vec![])
    });
    h.on(QUERY, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let bytes: Vec<u8> = carriers.iter().flat_map(|e| e.to_le_bytes()).collect();
        let p = cx.alloc(&bytes);
        cx.u32(rp, p);
        cx.u32(rp + 4, carriers.len() as u32);
        Ok(vec![])
    });
    h.on("manifold:render/world-overlay#draw-frame", ok);
    h.on("manifold:core/diagnostics#report", |_, _| Ok(vec![]));
    h
}

const SIMULATED: &str = "component Hook {
    sync var n = 0
}

client component Lens {
    needs hook: Hook
    var charges = 0
    var lets_go = 0

    on press(@game:charge) {
        charges += 1
    }

    on release(@game:charge) {
        lets_go += 1
    }
}
";

/// Client code hears this machine's presses of a Simulation action as of a Local
/// one: once per input tick, from the engine's action states [P1, P6; client-team].
#[test]
fn client_code_hears_a_press_of_a_simulation_action() {
    let backend = backend().expect("an engine");
    let linked = linked(build_with(
        &backend,
        &[("lens.pta", SIMULATED)],
        input_assets(),
    ));
    let decls = declared(&backend, &linked);
    let view = Rc::new(RefCell::new(states(1, 0, 0, 0)));
    let h = input_host(&decls, &backend, vec![4], &view);
    let mut run = Run::new(&linked, h);
    start(&mut run);
    let input = system_named(&decls, "patina_input");
    system(&mut run, input);
    assert_eq!(ints_of(&mut run, 4, "lens--client", 2), [0, 0]);
    // The charge (handle 0) pressed: heard once.
    *view.borrow_mut() = states(2, 0b01, 0b01, 0);
    system(&mut run, input);
    assert_eq!(ints_of(&mut run, 4, "lens--client", 2), [1, 0]);
    // Held: no new press.
    *view.borrow_mut() = states(3, 0b01, 0, 0);
    system(&mut run, input);
    assert_eq!(ints_of(&mut run, 4, "lens--client", 2), [1, 0]);
    // Let go.
    *view.borrow_mut() = states(4, 0, 0, 0b01);
    system(&mut run, input);
    assert_eq!(ints_of(&mut run, 4, "lens--client", 2), [1, 1]);
}

const HOLDS: &str = "component Hook {
    sync var n = 0
}

client component Lens {
    needs hook: Hook
    var held_frames = 0
    var mine = 0

    on frame {
        if entity.input.held(@game:zoom) { held_frames += 1 }
        if me.input.held(@game:zoom) { mine += 1 }
    }
}
";

/// `entity.input.held(@a)` in client code reads this machine's action states for
/// the machine's own body alone: another entity's input reads nothing held, while
/// `me.input` reads the machine's own.
#[test]
fn another_entitys_input_reads_nothing_held_in_client_code() {
    let backend = backend().expect("an engine");
    let linked = linked(build_with(&backend, &[("lens.pta", HOLDS)], input_assets()));
    let decls = declared(&backend, &linked);
    // Zoom (handle 1) held all along; entity 4 is this machine's body, 5 another.
    let view = Rc::new(RefCell::new(states(1, 0b10, 0b10, 0)));
    let h = input_host(&decls, &backend, vec![4, 5], &view);
    let mut run = Run::new(&linked, h);
    start(&mut run);
    let frame = system_named(&decls, "patina_frame");
    system(&mut run, frame);
    system(&mut run, frame);
    assert_eq!(
        ints_of(&mut run, 4, "lens--client", 2),
        [2, 2],
        "this machine's body: held"
    );
    assert_eq!(
        ints_of(&mut run, 5, "lens--client", 2),
        [0, 2],
        "another entity: nothing held; `me` still the machine's own"
    );
}

/// A `play_cue` in a function client code shares with the server would be the
/// server's sound, so client code's call of it is P0854; a client component's own
/// function plays the cue on this machine [P6; limits.md, client code].
#[test]
fn a_cue_in_a_function_shared_with_the_server_is_the_servers_sound() {
    let backend = backend().expect("an engine");
    let src = "component Hook {
    sync var n = 0
    pub fn ring() {
        entity.play_cue(@base:door_creak, at: entity.position)
    }
}

client component Fx {
    needs hook: Hook
    on frame {
        hook.ring()
    }
}
";
    let b = build(&backend, &[("fx.pta", src)]);
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].code, "P0854");
    // In the server's own code the same function is the server's sound event.
    let server = src.replace("        hook.ring()\n", "");
    let server = server.replace(
        "    pub fn ring() {",
        "    on use(other) {\n        ring()\n    }\n    pub fn ring() {",
    );
    let l = linked(build(&backend, &[("fx.pta", &server)]));
    let imports: Vec<String> = l
        .pir
        .imports
        .iter()
        .map(|i| format!("{}#{}", i.module.split('@').next().unwrap_or(""), i.name))
        .collect();
    assert!(
        imports.iter().any(|i| i.ends_with("sound-events#emit")),
        "{imports:#?}"
    );
    // A client component's own function plays here.
    let own = "client component Fx {
    fn ding() {
        entity.play_cue(@base:door_creak, at: entity.position)
    }
    on frame {
        ding()
    }
}
";
    let l = linked(build(&backend, &[("fx.pta", own)]));
    let imports: Vec<String> = l
        .pir
        .imports
        .iter()
        .map(|i| format!("{}#{}", i.module.split('@').next().unwrap_or(""), i.name))
        .collect();
    assert!(
        imports.iter().any(|i| i.ends_with("local-cues#play-sound")),
        "{imports:#?}"
    );
}

// ---- Client code's looks ----------------------------------------------------------------

const HAND: [f64; 3] = [1.0, 17.5, 0.25];

/// A client's frame, answered: the entities carrying the component, `hand_r` of the
/// drawn pose at [`HAND`], and `draw-frame`, whose bytes are kept.
fn client_host(
    h: &mut Scripted,
    backend: &Backend,
    carriers: Vec<u64>,
) -> Rc<RefCell<Vec<Vec<u8>>>> {
    let t = patina_wasm::abi::Types::new(&backend.resolve);
    let v = backend.resolved.version.clone();
    h.on(QUERY, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let bytes: Vec<u8> = carriers.iter().flat_map(|e| e.to_le_bytes()).collect();
        let p = cx.alloc(&bytes);
        cx.u32(rp, p);
        cx.u32(rp + 4, carriers.len() as u32);
        Ok(vec![])
    });
    let ret = t
        .result_of(&format!("manifold:entity/model-pose@{v}"), "frame-of")
        .unwrap();
    let (po, answer, _) = t.result_payload(&ret).unwrap();
    let (pose_at, _) = t.option_payload(&answer.unwrap()).unwrap();
    h.on("manifold:entity/model-pose#frame-of", move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + po, 1);
        for (k, x) in HAND.iter().enumerate() {
            cx.u64(rp + po + pose_at + 8 * k as u32, x.to_bits());
        }
        Ok(vec![])
    });
    let drawn: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let into = Rc::clone(&drawn);
    h.on(
        "manifold:render/world-overlay#draw-frame",
        move |cx, args| {
            into.borrow_mut().push(cx.bytes(args[0], args[1]));
            ok(cx, args)
        },
    );
    h.on("manifold:core/diagnostics#report", |_, _| Ok(vec![]));
    drawn
}

/// The engine's start of the client instance, then one frame.
fn frame(run: &mut Run<'_>) {
    start(run);
    run.call("patina.export.run_system", &[Val::I32(0), Val::I32(1)])
        .unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

fn idx(backend: &Backend, ty: &str, name: &str) -> u8 {
    backend.bundle.schemas.variant(ty, name).unwrap().index as u8
}

fn put_at(backend: &Backend, out: &mut Vec<u8>, p: [f64; 3]) {
    out.push(idx(backend, "FramePoint", "At"));
    for x in p {
        out.extend(x.to_le_bytes());
    }
}

/// A line from the hand a metre up, brass and occluded, `width` wide.
fn brass_line(backend: &Backend, width: f32) -> Vec<u8> {
    let up = [HAND[0], HAND[1] + 1.0, HAND[2]];
    let mut out = vec![idx(backend, "FrameShape", "Line")];
    put_at(backend, &mut out, HAND);
    put_at(backend, &mut out, up);
    out.push(idx(backend, "Color", "Srgba8"));
    out.extend([0xc8, 0x9b, 0x5a, 0xff]);
    out.push(0);
    out.extend(width.to_le_bytes());
    out.push(idx(backend, "DepthMode", "Occluded"));
    out
}

/// Every shape's width is in screen pixels, held to 0.5 to 64: a thinner one is
/// drawn at 0.5, a wider one at 64.
#[test]
fn a_shapes_width_is_held_to_half_a_pixel_and_64() {
    let backend = backend().expect("an engine");
    let src = "client component Marks {
    on frame {
        let hand = entity.socket(@base:hand_r)
        draw.line(from: hand, to: hand + 1m * .up, width: 0.1)
        draw.line(from: hand, to: hand + 1m * .up, width: 100.0)
        draw.line(from: hand, to: hand + 1m * .up, width: 64.0)
    }
}
";
    let linked = linked(build(&backend, &[("marks.pta", src)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    let drawn = client_host(&mut h, &backend, vec![4]);
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    let mut want = vec![3u8];
    want.extend(brass_line(&backend, 0.5));
    want.extend(brass_line(&backend, 64.0));
    want.extend(brass_line(&backend, 64.0));
    assert_eq!(*drawn.borrow(), [want]);
}

/// A frame's labels past 128 are left out; the frame's other shapes are drawn.
#[test]
fn a_frames_labels_past_128_are_left_out() {
    let backend = backend().expect("an engine");
    let src = "client component Marks {
    on frame {
        let hand = entity.socket(@base:hand_r)
        for i in 0 until 130 {
            draw.text(\"ok\", at: hand)
        }
        draw.line(from: hand, to: hand + 1m * .up)
    }
}
";
    let linked = linked(build(&backend, &[("marks.pta", src)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    let drawn = client_host(&mut h, &backend, vec![4]);
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    let drawn = drawn.borrow();
    assert_eq!(drawn.len(), 1);
    // The count of shapes, a varint: 129 (128 labels and the line).
    assert_eq!(drawn[0][..2], [0x81, 0x01], "128 labels and the line");
    let line = brass_line(&backend, 2.0);
    assert!(
        drawn[0].ends_with(&line),
        "the line after the labels is drawn"
    );
}

// ---- The player's device ---------------------------------------------------------------

/// `manifold:input_device_view` as the engine's `InputDeviceView`: a gamepad, of the
/// engine's family `family` (its `GamepadFamily`'s index).
fn device_view(backend: &Backend, family: u8) -> Vec<u8> {
    patina_host::value::encode_payload(
        &backend.bundle.schemas,
        "input-device",
        &Value::record([
            ("prompt_device", Value::Uint(1)),
            ("ui_mode", Value::Uint(1)),
            ("family", Value::some(Value::Uint(u64::from(family)))),
            ("bindings_generation", Value::Uint(300)),
        ]),
    )
    .expect("the engine's `input-device` encodes")
}

const PADS: &str = "component Hook {
    sync var n = 0
}

client component Pad {
    needs hook: Hook
    var pad = -1

    on frame {
        if let g = me.gamepad {
            if g == .switch_pro {
                pad = 2
            } else if g == .joycon_pair {
                pad = 3
            } else if g == .joycon {
                pad = 4
            } else if g == .other {
                pad = 8
            } else {
                pad = 0
            }
        }
    }
}
";

/// The Nintendo pads' families are named plainly: the engine's `NintendoPro`,
/// `NintendoJoyConPair`, `NintendoJoyConSingle` and `Generic` read `switch_pro`,
/// `joycon_pair`, `joycon` and `other`.
#[test]
fn the_nintendo_pads_are_named_plainly() {
    let backend = backend().expect("an engine");
    let linked = linked(build_with(&backend, &[("pad.pta", PADS)], input_assets()));
    let decls = declared(&backend, &linked);
    let res = &backend.bundle.description.resources;
    let (me_id, device_id) = (res["local_player"].type_id, res["input_device"].type_id);
    // The engine's `GamepadFamily` (`manifold-net-types` `input.rs`), sent as its
    // index: Xbox, PlayStation, NintendoPro, NintendoJoyConPair, NintendoJoyConSingle,
    // GameCube, SteamController, SteamDeck, Generic.
    for (engine, family, want) in [
        ("NintendoPro", 2, 2),
        ("NintendoJoyConPair", 3, 3),
        ("NintendoJoyConSingle", 4, 4),
        ("Generic", 8, 8),
    ] {
        let view = device_view(&backend, family);
        let mut h = Scripted::new();
        fresh(&mut h, &decls, 4, true);
        h.on(READ, move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let id = args[1].i64() as u64;
            if id == me_id {
                cx.list_at(rp, 1, 4, &local_player());
            } else if id == device_id {
                cx.list_at(rp, 1, 4, &view);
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
        h.on("manifold:render/world-overlay#draw-frame", ok);
        let mut run = Run::new(&linked, h);
        start(&mut run);
        let frame = system_named(&decls, "patina_frame");
        system(&mut run, frame);
        assert_eq!(ints_of(&mut run, 4, "pad--client", 1), [want], "{engine}");
    }
}

// ---- A request's string ----------------------------------------------------------------

/// A string a request carries is at most 256 bytes: the request is declared to the
/// engine with room for 256 bytes of it and no more, and client code sends one of 256
/// bytes and drops one of 257 (the server would drop it).
#[test]
fn a_request_string_is_at_most_256_bytes() {
    let backend = backend().expect("an engine");
    let src = format!(
        "component Board {{
    var said = 0

    on request say(player: Player, note: string) {{
        said += 1
    }}
}}

client component Pen {{
    var sent = false

    on frame {{
        if sent {{ return }}
        requests.send(Board.say, note: \"{}\")
        requests.send(Board.say, note: \"{}\")
        sent = true
    }}
}}
",
        "a".repeat(256),
        "b".repeat(257)
    );
    let linked = linked(build(&backend, &[("board.pta", &src)]));
    let decls = declared(&backend, &linked);
    let reqs = items(at(&decls, "script.requests"));
    assert_eq!(reqs.len(), 1);
    // As a screen sends it, the larger form: the list's length (5), the string's
    // case and length (6) and its 256 bytes.
    assert_eq!(uint(at(&reqs[0], "max_bytes")), 5 + 6 + 256);

    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    client_host(&mut h, &backend, vec![4]);
    let sent: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let into = Rc::clone(&sent);
    h.on("manifold:net/requests#send", move |cx, args| {
        into.borrow_mut().push(cx.bytes(args[5], args[6]));
        ok(cx, args)
    });
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    let sent = sent.borrow();
    assert_eq!(sent.len(), 1, "the 257-byte string is not sent");
    let mut want = vec![0x80, 0x02];
    want.extend("a".repeat(256).bytes());
    assert_eq!(sent[0], want, "the 256-byte one, its length and bytes");
}
