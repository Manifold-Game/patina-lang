//! items-screens-1: traces, a release's `held`, requests, client code's looks and
//! screens, compiled (`specs/items-screens-1.md`). Each mod is built from strings
//! through every stage against Manifold's real host bundle, and its linked module run
//! on a scripted host (`patina_interp::scripted`). Fails without an engine.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// The first error building `src` alone: its code and words.
fn refused(src: &str) -> (&'static str, String) {
    let backend = backend().expect("an engine");
    first_error(&build(&backend, &[("mod.pta", src)]))
}

/// The imports of the module `src` builds to, as `interface#function`.
fn imports(src: &str) -> Vec<String> {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", src)]));
    linked
        .pir
        .imports
        .iter()
        .map(|i| format!("{}#{}", i.module, i.name))
        .collect()
}

/// Entity rows as `entity.read-entities` gives them: each handle, id and place.
fn rows(rows: &[(u64, u64, [f64; 3])]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    for (handle, id, at) in rows {
        out.extend_from_slice(&handle.to_le_bytes());
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        for c in at {
            out.extend_from_slice(&c.to_le_bytes());
        }
        out.extend_from_slice(&0f32.to_le_bytes());
        out.extend_from_slice(&0f32.to_le_bytes());
    }
    out
}

// ---- I4: `world.trace(from:, to:)` (dec:1286-1288) ----------------------------------

const TRACER: &str = "component Tracer {
    var depth = 0.0
    var hits = 0

    on use(other) {
        let from = entity.position
        if let h = world.trace(from: from, to: from + 10m * .down, hits: .blocks) {
            depth = h.distance / 1m
            hits += 1
        }
    }
}
";

/// A trace's call as the host saw it: the two ends and the spec's bytes.
type Traced = (Vec<f64>, Vec<u8>);

/// `Tracer` used once, its entity at (1, 70, 2), the host's trace answering a hit
/// `distance` along when given: the part after, and what the host was asked.
fn traced(distance: Option<f32>) -> (Vec<u8>, Vec<Traced>) {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", TRACER)]));
    let mut h = Scripted::new();
    h.server = true;
    h.parts.insert(
        (4, part("tracer")),
        Bytes::default().float(0.0).int(0).done(),
    );
    h.on("manifold:entity/entity#read-entities", |cx, args| {
        let rp = args[3].i32() as u32;
        cx.list_at(rp, 0, 4, &rows(&[(4, 40, [1.0, 70.0, 2.0])]));
        Ok(vec![])
    });
    let asked: Rc<RefCell<Vec<Traced>>> = Rc::default();
    let seen = Rc::clone(&asked);
    h.on("manifold:entity/entity#trace", move |cx, args| {
        // space (two halves), from, to, the spec's pointer and length, the
        // return area.
        let ends: Vec<f64> = args[2..8].iter().map(|v| v.f64()).collect();
        let (sp, sn) = (args[8].i32() as u32, args[9].i32() as u32);
        let spec = cx.mem.read(sp, sn).unwrap().to_vec();
        seen.borrow_mut().push((ends, spec));
        let rp = args[10].i32() as u32;
        cx.u8(rp, 0);
        match distance {
            None => cx.u8(rp + 4, 0),
            Some(d) => {
                let mut hit = vec![1u8];
                for c in [1.0f64, 70.0 - f64::from(d), 2.0] {
                    hit.extend_from_slice(&c.to_le_bytes());
                }
                for c in [0.0f32, 1.0, 0.0] {
                    hit.extend_from_slice(&c.to_le_bytes());
                }
                hit.extend_from_slice(&d.to_le_bytes());
                hit.extend_from_slice(&[0, 0, 0]);
                cx.list_at(rp + 4, 1, 4, &hit);
            }
        }
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Tracer", "use", (4, 40), (5, 50)).unwrap();
    let part = run.host().parts[&(4, part("tracer"))].clone();
    let asked = asked.borrow().clone();
    (part, asked)
}

#[test]
fn a_world_trace_asks_along_the_segment_and_reads_the_nearest_hit() {
    let (part, asked) = traced(Some(3.5));
    assert_eq!(
        asked,
        [(
            vec![1.0, 70.0, 2.0, 1.0, 60.0, 2.0],
            // TraceSpecWire: blocks, a ray, the nearest one.
            vec![1, 0, 0, 0, 0, 1],
        )]
    );
    assert_eq!(part, Bytes::default().float(3.5).int(1).done());
}

#[test]
fn a_world_trace_that_hits_nothing_is_none() {
    let (part, asked) = traced(None);
    assert_eq!(asked.len(), 1);
    assert_eq!(part, Bytes::default().float(0.0).int(0).done());
}

#[test]
fn a_world_trace_computes_only_and_waits_for_server_code_in_predicted_code() {
    // A score may call it: it only reads.
    let src = "component Sight {
    fn clear(at: Vec3) -> bool {
        if let h = world.trace(from: at, to: at + 2m * .up) { return false }
        return true
    }
}
";
    let backend = backend().expect("an engine");
    let b = build(&backend, &[("mod.pta", src)]);
    assert!(
        !b.diagnostics.iter().any(|d| d.is_error()),
        "{:?}",
        b.diagnostics
    );
    // A predicted handler's trace is the engine's rewound one: `world.trace`, never
    // rewound, is the server's.
    let (code, words) = refused(
        "component Peek {
    sync var seen = 0

    predicted on press(@game:cast) {
        if let h = world.trace(from: entity.position, to: entity.position + 2m * .up) {
            seen += 1
        }
    }
}
",
    );
    assert!(code.starts_with("P0"), "{code}: {words}");
}

#[test]
fn a_mod_that_traces_no_segment_imports_nothing_new() {
    let all = imports(TRACER);
    assert!(all.iter().any(|i| i.ends_with("#trace")), "{all:?}");
    let none = imports(
        "component Tracer {
    var hits = 0

    on use(other) { hits += 1 }
}
",
    );
    assert!(!none.iter().any(|i| i.ends_with("#trace")), "{none:?}");
}

// ---- I5: a server `on release`'s `held` (dec:1239-1245, 1420-1422) -----------------

/// The events a host raised: each key and its values' bytes.
type Raised = Rc<RefCell<Vec<(String, Vec<u8>)>>>;

const CHARGER: &str = "component Charger {
    var last = 0s
    var releases = 0

    on release(@game:cast, held: time) {
        last = held
        releases += 1
    }
}
";

/// The server's host for a relay: the body's lasting id, the session's rate, and
/// a raise that keeps its values.
fn relay_host(raised: Raised) -> Scripted {
    let mut h = Scripted::new();
    h.server = true;
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, args[0].i64() as u64);
        cx.u64(rp + 24, 40);
        Ok(vec![])
    });
    h.on("manifold:world/world-time#tick-rate", |_, _| {
        Ok(vec![Val::I32(20)])
    });
    h.on("manifold:entity/messages#raise", move |cx, args| {
        let key = cx.text(args[1], args[2]);
        let values = cx
            .mem
            .read(args[3].i32() as u32, args[4].i32() as u32)
            .unwrap()
            .to_vec();
        raised.borrow_mut().push((key, values));
        let rp = args.last().unwrap().i32() as u32;
        cx.u8(rp, 0);
        Ok(vec![])
    });
    h
}

#[test]
fn a_server_release_is_given_how_long_it_was_held() {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", CHARGER)]));
    let raised: Raised = Rc::default();
    let mut run = Run::new(&linked, relay_host(Rc::clone(&raised)));
    // 30 input ticks at 20 a second: a second and a half.
    run.predicted(
        "Charger.release@game:cast#relay",
        4,
        Trigger::Release { held: 30 },
    )
    .unwrap();
    let raised = raised.borrow().clone();
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!(raised[0].0, "charger.release.game.cast");
    assert_eq!(raised[0].1, 1.5f64.to_le_bytes().to_vec());
}

#[test]
fn a_press_and_a_release_that_names_no_time_raise_nothing_with_their_event() {
    let backend = backend().expect("an engine");
    let src = "component Tapper {
    var taps = 0

    on press(@game:cast) { taps += 1 }
    on release(@game:cast) { taps += 1 }
}
";
    let linked = linked(build(&backend, &[("mod.pta", src)]));
    let raised: Raised = Rc::default();
    let mut run = Run::new(&linked, relay_host(Rc::clone(&raised)));
    run.predicted("Tapper.press@game:cast#relay", 4, Trigger::Press)
        .unwrap();
    run.predicted(
        "Tapper.release@game:cast#relay",
        4,
        Trigger::Release { held: 3 },
    )
    .unwrap();
    let raised = raised.borrow().clone();
    assert_eq!(raised.len(), 2, "{raised:?}");
    assert!(raised.iter().all(|(_, v)| v.is_empty()), "{raised:?}");
    assert!(
        !linked
            .pir
            .functions
            .iter()
            .any(|f| f.name == "patina.host.emit_with"),
        "a relay with nothing to raise needs no values"
    );
}

#[test]
fn a_press_is_still_given_nothing() {
    let (code, words) = refused(
        "component Tapper {
    var taps = 0

    on press(@game:cast, held: time) { taps += 1 }
}
",
    );
    assert!(code.starts_with("P0"), "{code}: {words}");
}

// ---- I3: a request whose values don't decode, said (dec:451-457) -------------------

const COUNTER: &str = "component Tally {
    var total = 0

    on request add(player: Player, n: int) {
        total += n
    }
}
";

/// Where the test puts a request's value bytes for the guest.
const VALUES: u32 = 3 << 20;

/// `patina.request.Tally.add` on entity 4, from the player with id (1, 2).
fn add(run: &mut Run<'_>, bytes: &[u8]) {
    run.m.mem.ensure(VALUES + bytes.len() as u32 + 8);
    run.m.mem.write(VALUES, bytes).unwrap();
    run.call(
        "patina.request.Tally.add",
        &[
            Val::I32(1),
            Val::I64(4),
            Val::I64(40),
            Val::I64(9),
            Val::I64(1),
            Val::I64(2),
            Val::I32(VALUES as i32),
            Val::I32(bytes.len() as i32),
            Val::I32(0),
        ],
    )
    .expect("runs");
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

#[test]
fn a_request_whose_values_are_not_its_handlers_is_dropped_in_words() {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("tally.pta", COUNTER)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("tally")), default_of(&decls, "tally"));
    players_mocks(&mut h, &backend, Vec::new);
    let lines: Rc<RefCell<Vec<(String, i32, i32)>>> = Rc::default();
    let seen = Rc::clone(&lines);
    h.on("manifold:core/diagnostics#log", move |cx, args| {
        let text = String::from_utf8(cx.bytes(args[1], args[2])).unwrap();
        seen.borrow_mut().push((text, args[0].i32(), args[4].i32()));
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    // 3, as client code sends it: runs, and says nothing.
    add(&mut run, &[6]);
    assert!(lines.borrow().is_empty(), "{:?}", lines.borrow());
    // Too many bytes, and none: each dropped, and said, at the handler.
    add(&mut run, &[6, 6]);
    add(&mut run, &[]);
    assert_eq!(
        run.host().parts[&(4, part("tally"))],
        Bytes::default().int(3).done()
    );
    let lines = lines.borrow();
    assert_eq!(lines.len(), 2, "{lines:#?}");
    for (text, level, site) in lines.iter() {
        assert_eq!(text, patina_manifold::requests::DROPPED_WORDS);
        assert_eq!(*level, 3, "a warning");
        let pos = linked.pir.sites[*site as usize].pos;
        assert_eq!(pos.line, 4, "at the handler: {pos:?}");
    }
}

// ---- I6: client code's looks (dec:1289-1297) -----------------------------------------

/// A client's frame, answered: the entities carrying the component, `hand_r` of the
/// drawn pose at [`HAND`], and `draw-frame`, whose bytes are kept.
fn client_host(
    h: &mut Scripted,
    backend: &patina_manifold::Backend,
    carriers: Vec<u64>,
) -> Rc<RefCell<Vec<Vec<u8>>>> {
    let t = patina_wasm::abi::Types::new(&backend.resolve);
    let v = backend.resolved.version.clone();
    h.on(
        "manifold:ecs/resource-bundle#[method]resource-bundle-handle.query-entities",
        move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let bytes: Vec<u8> = carriers.iter().flat_map(|e| e.to_le_bytes()).collect();
            let p = cx.alloc(&bytes);
            cx.u32(rp, p);
            cx.u32(rp + 4, carriers.len() as u32);
            Ok(vec![])
        },
    );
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

const HAND: [f64; 3] = [1.0, 17.5, 0.25];

/// The engine's start of the client instance, then one frame.
fn frame(run: &mut Run<'_>) {
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + 16);
    run.m.mem.write(AT, &[1, 1]).unwrap();
    run.call("patina.export.start", &[Val::I32(AT as i32), Val::I32(2)])
        .unwrap();
    run.call("patina.export.run_system", &[Val::I32(0), Val::I32(1)])
        .unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

fn idx(backend: &patina_manifold::Backend, ty: &str, name: &str) -> u8 {
    backend.bundle.schemas.variant(ty, name).unwrap().index as u8
}

fn put_at(backend: &patina_manifold::Backend, out: &mut Vec<u8>, p: [f64; 3]) {
    out.push(idx(backend, "FramePoint", "At"));
    for x in p {
        out.extend(x.to_le_bytes());
    }
}

fn style(
    backend: &patina_manifold::Backend,
    out: &mut Vec<u8>,
    rgba: [u8; 4],
    width: f32,
    depth: &str,
) {
    out.push(idx(backend, "Color", "Srgba8"));
    out.extend(rgba);
    out.push(0);
    out.extend(width.to_le_bytes());
    out.push(idx(backend, "DepthMode", depth));
}

const MARKS: &str = "client component Marks {
    on frame {
        let hand = entity.socket(@base:hand_r)
        draw.line(from: hand, to: hand + 1m * .up, colour: .red, width: 4.0, on_top: true)
        draw.line(from: hand, to: hand + 1m * .up)
        draw.text(\"hi\", at: hand, colour: .rgb(10, g: 20, b: 300, alpha: 0.5), size: .large)
    }
}
";

#[test]
fn client_code_draws_in_a_colour_a_width_and_on_top_and_draws_words() {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("marks.pta", MARKS)]));
    let decls = declared(&backend, &linked);
    const BODY: u64 = 4;
    let mut h = Scripted::new();
    fresh(&mut h, &decls, BODY, true);
    let drawn = client_host(&mut h, &backend, vec![BODY]);
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    let up = [HAND[0], HAND[1] + 1.0, HAND[2]];
    let mut styled = vec![idx(&backend, "FrameShape", "Line")];
    put_at(&backend, &mut styled, HAND);
    put_at(&backend, &mut styled, up);
    style(
        &backend,
        &mut styled,
        [0xe0, 0x40, 0x40, 0xff],
        4.0,
        "Always",
    );
    let mut plain = vec![idx(&backend, "FrameShape", "Line")];
    put_at(&backend, &mut plain, HAND);
    put_at(&backend, &mut plain, up);
    style(
        &backend,
        &mut plain,
        [0xc8, 0x9b, 0x5a, 0xff],
        2.0,
        "Occluded",
    );
    let mut label = vec![idx(&backend, "FrameShape", "Label")];
    put_at(&backend, &mut label, HAND);
    label.extend([1, 1, 2]);
    label.extend(b"hi");
    // 300 is held at 255; half clear is 128.
    label.extend([10, 20, 255, 128]);
    label.push(idx(&backend, "LabelSize", "large"));
    label.extend([0, 0, 0]);
    label.push(idx(&backend, "LabelTextAlign", "center"));
    label.push(idx(&backend, "LabelImagePlacement", "left"));
    label.push(idx(&backend, "DepthMode", "Occluded"));
    let mut want = vec![3u8];
    want.extend(styled);
    want.extend(plain);
    want.extend(label);
    assert_eq!(*drawn.borrow(), [want]);
}

#[test]
fn words_past_their_most_are_left_out() {
    let backend = backend().expect("an engine");
    let long = "x".repeat(300);
    let src = format!(
        "client component Marks {{
    on frame {{
        let hand = entity.socket(@base:hand_r)
        draw.text(\"{long}\", at: hand)
        draw.text(\"ok\", at: hand)
    }}
}}
"
    );
    let src = src.as_str();
    let linked = linked(build(&backend, &[("marks.pta", src)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    let drawn = client_host(&mut h, &backend, vec![4]);
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    let drawn = drawn.borrow();
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0][0], 1, "one label: the long words are left out");
}

const FX: &str = "client component Fx {
    on frame {
        let hand = entity.socket(@base:hand_r)
        entity.play_cue(@base:door_creak, at: hand)
        entity.play_particles(@game:sparks, at: hand, scale: 2.0)
        camera.shake(strength: 2deg, for: 0.5s)
    }
}
";

#[test]
fn client_code_plays_a_sound_and_particles_here_and_shakes_the_camera() {
    let backend = backend().expect("an engine");
    let mut assets = assets();
    assets.add("particles", "game:sparks");
    let linked = linked(build_with(&backend, &[("fx.pta", FX)], assets));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    client_host(&mut h, &backend, vec![4]);
    h.on("manifold:render/local-cues#play-sound", |_, _| {
        Ok(vec![Val::I64(1)])
    });
    h.on("manifold:render/local-cues#play-fx", |_, _| {
        Ok(vec![Val::I64(2)])
    });
    h.on("manifold:render/camera#add-shake", ok);
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    let text_of = |a: &Val, n: &Val| {
        String::from_utf8_lossy(run.m.mem.read(a.i32() as u32, n.i32() as u32).unwrap())
            .into_owned()
    };
    let host = &run.m.host;
    let sound = host.asked("manifold:render/local-cues#play-sound");
    assert_eq!(sound.len(), 1);
    assert_eq!(
        text_of(&sound[0].args[0], &sound[0].args[1]),
        "base:door_creak"
    );
    assert_eq!(sound[0].args[2], Val::I32(1), "at the place");
    assert_eq!(sound[0].args[3], Val::F64(HAND[0]));
    let fx = host.asked("manifold:render/local-cues#play-fx");
    assert_eq!(fx.len(), 1);
    assert_eq!(text_of(&fx[0].args[0], &fx[0].args[1]), "game:sparks");
    assert_eq!(fx[0].args[5], Val::I32(0), "facing up: none");
    assert_eq!(fx[0].args[9], Val::F32(2.0));
    let shake = host.asked("manifold:render/camera#add-shake");
    assert_eq!(shake.len(), 1);
    // Two degrees, 15 Hz, half a second, at no place, 16 m.
    let Val::F32(amp) = shake[0].args[0] else {
        panic!("{:?}", shake[0].args)
    };
    assert!((amp - 2.0).abs() < 1e-5);
    assert_eq!(shake[0].args[1], Val::F32(15.0));
    assert_eq!(shake[0].args[2], Val::F32(0.5));
    assert_eq!(shake[0].args[3], Val::I32(0));
    // And nothing of the server's: no sound event.
    assert!(host.asked("manifold:audio/sound-events#emit").is_empty());
}

#[test]
fn shaking_playing_and_drawing_words_are_client_codes() {
    for line in [
        "camera.shake(strength: 2deg, for: 1s)",
        "draw.text(\"no\", at: entity.position)",
        "entity.play_particles(@game:sparks, at: entity.position)",
    ] {
        let src = format!(
            "component Loud {{
    on use(other) {{
        {line}
    }}
}}
"
        );
        let backend = backend().expect("an engine");
        let mut assets = assets();
        assets.add("particles", "game:sparks");
        let b = build_with(&backend, &[("mod.pta", &src)], assets);
        let (code, words) = first_error(&b);
        assert_eq!(code, "P0860", "{line}: {words}");
    }
}

// ---- `draw.box` [tier 1] -------------------------------------------------------------

/// A box as the engine takes it: kind, the corners, not turned, the style.
fn boxed(
    backend: &patina_manifold::Backend,
    min: [f64; 3],
    max: [f64; 3],
    rgba: [u8; 4],
    width: f32,
    depth: &str,
) -> Vec<u8> {
    let mut out = vec![idx(backend, "FrameShape", "Box")];
    for x in min.into_iter().chain(max) {
        out.extend(x.to_le_bytes());
    }
    for x in [0f32, 0.0, 0.0, 1.0] {
        out.extend(x.to_le_bytes());
    }
    style(backend, &mut out, rgba, width, depth);
    out
}

const BOXES: &str = "client component Boxes {
    on frame {
        let hand = entity.socket(@base:hand_r)
        draw.box(at: hand, size: 2m * .east + 4m * .up + 1m * .south, colour: .green, width: 6.0, on_top: true)
        draw.box(at: hand, size: 1m * .up)
        draw.box(at: hand, size: -2m * .up, width: 100.0)
        draw.box(at: hand, size: 1m * .up, width: 0.1)
        draw.box(at: hand, size: (1.0 / 0.0) * .up)
    }
}
";

#[test]
fn client_code_draws_a_box_centred_on_a_place_in_its_style() {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("boxes.pta", BOXES)]));
    let decls = declared(&backend, &linked);
    const BODY: u64 = 4;
    let mut h = Scripted::new();
    fresh(&mut h, &decls, BODY, true);
    let drawn = client_host(&mut h, &backend, vec![BODY]);
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    let [x, y, z] = HAND;
    let brass = [0xc8, 0x9b, 0x5a, 0xff];
    // The given values: 2 m east, 4 m up, 1 m south across, green, 6 px, on top.
    let mut want = vec![4u8];
    want.extend(boxed(
        &backend,
        [x - 1.0, y - 2.0, z - 0.5],
        [x + 1.0, y + 2.0, z + 0.5],
        [0x50, 0xc8, 0x50, 0xff],
        6.0,
        "Always",
    ));
    // The defaults: brass, 2 px, hidden behind the world.
    let flat = ([x, y - 0.5, z], [x, y + 0.5, z]);
    want.extend(boxed(&backend, flat.0, flat.1, brass, 2.0, "Occluded"));
    // A size's sign isn't read, and a width is held to 64 px and to half a pixel.
    want.extend(boxed(
        &backend,
        [x, y - 1.0, z],
        [x, y + 1.0, z],
        brass,
        64.0,
        "Occluded",
    ));
    want.extend(boxed(&backend, flat.0, flat.1, brass, 0.5, "Occluded"));
    // A box that isn't finite is left out.
    assert_eq!(*drawn.borrow(), [want]);
}

#[test]
fn a_box_is_client_codes() {
    let backend = backend().expect("an engine");
    let src = "component Loud {
    on use(other) {
        draw.box(at: entity.position, size: 1m * .up)
    }
}
";
    let b = build(&backend, &[("mod.pta", src)]);
    let (code, words) = first_error(&b);
    assert_eq!(code, "P0860", "{words}");
    assert!(words.contains("draws on players' machines"), "{words}");
}

// ---- `draw.marker`, a ring's radius, a frame's line points [tier 1] -----------------

/// A line between two places, as the engine takes it, in a style.
fn line_of(
    backend: &patina_manifold::Backend,
    from: [f64; 3],
    to: [f64; 3],
    rgba: [u8; 4],
    width: f32,
    depth: &str,
) -> Vec<u8> {
    let mut out = vec![idx(backend, "FrameShape", "Line")];
    put_at(backend, &mut out, from);
    put_at(backend, &mut out, to);
    style(backend, &mut out, rgba, width, depth);
    out
}

/// A marker's three lines: along x, then y, then z, each `half` each way of `at`.
fn marker_of(
    backend: &patina_manifold::Backend,
    at: [f64; 3],
    half: f64,
    rgba: [u8; 4],
    width: f32,
    depth: &str,
) -> Vec<u8> {
    let mut out = Vec::new();
    for k in 0..3 {
        let (mut from, mut to) = (at, at);
        from[k] -= half;
        to[k] += half;
        out.extend(line_of(backend, from, to, rgba, width, depth));
    }
    out
}

const BRASS: [u8; 4] = [0xc8, 0x9b, 0x5a, 0xff];

/// One frame of `src`'s client component on one entity: what `draw-frame` was given.
fn drawn_by(src: &str) -> (std::sync::Arc<patina_manifold::Backend>, Vec<Vec<u8>>) {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("draws.pta", src)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    let drawn = client_host(&mut h, &backend, vec![4]);
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    let out = drawn.borrow().clone();
    (backend, out)
}

const MARKERS: &str = "client component Markers {
    on frame {
        let hand = entity.socket(@base:hand_r)
        draw.marker(at: hand, colour: .red, size: 0.5m, width: 4.0, on_top: true)
        draw.marker(at: hand)
        draw.marker(at: hand, size: -1m, width: 100.0)
        draw.marker(at: hand, size: (1.0 / 0.0) * 1m)
    }
}
";

/// A marker is three lines through its place, one along each axis, `size` long in
/// all (0.25 m when none, its sign not read), in the style the call names.
#[test]
fn client_code_draws_a_marker_as_three_lines_in_its_style() {
    let (backend, drawn) = drawn_by(MARKERS);
    let mut want = vec![9u8];
    want.extend(marker_of(
        &backend,
        HAND,
        0.25,
        [0xe0, 0x40, 0x40, 0xff],
        4.0,
        "Always",
    ));
    want.extend(marker_of(&backend, HAND, 0.125, BRASS, 2.0, "Occluded"));
    want.extend(marker_of(&backend, HAND, 0.5, BRASS, 64.0, "Occluded"));
    // A marker that isn't finite is left out.
    assert_eq!(drawn, [want]);
}

#[test]
fn a_marker_is_client_codes() {
    let backend = backend().expect("an engine");
    let src = "component Loud {
    on use(other) {
        draw.marker(at: entity.position)
    }
}
";
    let b = build(&backend, &[("mod.pta", src)]);
    let (code, words) = first_error(&b);
    assert_eq!(code, "P0860", "{words}");
}

/// A ring as the engine takes it from a place: kind, `At(centre)`, the normal and
/// the radius (`f32`s), 32 segments, the plain style.
fn ring_of(backend: &patina_manifold::Backend, at: [f64; 3], normal: [f32; 3], r: f32) -> Vec<u8> {
    let mut out = vec![idx(backend, "FrameShape", "Ring")];
    put_at(backend, &mut out, at);
    for x in normal.into_iter().chain([r]) {
        out.extend(x.to_le_bytes());
    }
    out.push(32);
    style(backend, &mut out, BRASS, 2.0, "Occluded");
    out
}

/// The engine refuses a whole frame for a ring of a negative radius or a normal of
/// no length: a negative radius is drawn as its length, as a box's size is, and a
/// ring with no normal is left out.
#[test]
fn a_rings_negative_radius_is_its_length_and_a_ring_with_no_normal_is_left_out() {
    let src = "client component Rings {
    on frame {
        let hand = entity.socket(@base:hand_r)
        draw.ring(at: hand, normal: 1.0 * .up, radius: -2m)
        draw.ring(at: hand, normal: 0.0 * .up, radius: 1m)
        draw.ring(at: hand, normal: 1.0 * .up, radius: 1m)
    }
}
";
    let (backend, drawn) = drawn_by(src);
    let mut want = vec![2u8];
    want.extend(ring_of(&backend, HAND, [0.0, 1.0, 0.0], 2.0));
    want.extend(ring_of(&backend, HAND, [0.0, 1.0, 0.0], 1.0));
    assert_eq!(drawn, [want]);
}

/// The engine takes 65,536 line points a frame from a mod as well as 2,048 shapes,
/// and refuses the whole frame past either. A ring is 33 points, a rope 17, a line
/// 2: a shape that would pass the points is left out, as one past the shapes is, and
/// a smaller one after it still fits.
#[test]
fn a_shape_past_the_frames_line_points_is_left_out_at_the_edge() {
    let src = "client component Many {
    on frame {
        let hand = entity.socket(@base:hand_r)
        let up = hand + 1m * .up
        for i in 0..1985 {
            draw.ring(at: hand, normal: 1.0 * .up, radius: 1m)
        }
        draw.ring(at: hand, normal: 1.0 * .up, radius: 1m)
        draw.rope(from: hand, to: up, sag: 0.1)
        for i in 0..7 {
            draw.line(from: hand, to: up)
        }
        draw.line(from: hand, to: up)
        draw.marker(at: hand)
    }
}
";
    let (backend, drawn) = drawn_by(src);
    assert_eq!(drawn.len(), 1);
    let bytes = &drawn[0];
    // 1,985 rings are 65,505 points; a 1,986th would be 65,538, and is left out.
    // The rope makes 65,522 and seven lines 65,536, the most: the eighth line and
    // the marker are left out. 1,993 shapes, its count two bytes.
    assert_eq!(bytes[..2], [0x80 | (1993 & 0x7f) as u8, (1993 >> 7) as u8]);
    let ring = ring_of(&backend, HAND, [0.0, 1.0, 0.0], 1.0);
    let line = line_of(
        &backend,
        HAND,
        [HAND[0], HAND[1] + 1.0, HAND[2]],
        BRASS,
        2.0,
        "Occluded",
    );
    let rope = 1 + 25 + 25 + 4 + 1 + (line.len() - 51);
    assert_eq!(bytes.len(), 2 + 1985 * ring.len() + rope + 7 * line.len());
    assert_eq!(bytes[2..2 + ring.len()], ring[..]);
    assert_eq!(bytes[bytes.len() - line.len()..], line[..]);
}

/// A marker is three shapes: with two left of the frame's 2,048 it is left out
/// whole, and the lines after it still fit.
#[test]
fn a_marker_that_does_not_fit_whole_is_left_out() {
    let src = "client component Many {
    on frame {
        let hand = entity.socket(@base:hand_r)
        let up = hand + 1m * .up
        for i in 0..2046 {
            draw.line(from: hand, to: up)
        }
        draw.marker(at: hand)
        draw.line(from: hand, to: up)
        draw.line(from: hand, to: up)
        draw.line(from: hand, to: up)
    }
}
";
    let (backend, drawn) = drawn_by(src);
    assert_eq!(drawn.len(), 1);
    let bytes = &drawn[0];
    assert_eq!(bytes[..2], [0x80 | (2048 & 0x7f) as u8, (2048 >> 7) as u8]);
    let line = line_of(
        &backend,
        HAND,
        [HAND[0], HAND[1] + 1.0, HAND[2]],
        BRASS,
        2.0,
        "Occluded",
    );
    assert_eq!(bytes.len(), 2 + 2048 * line.len());
    assert_eq!(bytes[bytes.len() - line.len()..], line[..]);
}

// ---- I2: `requests.send` from client code (dec:447-450) ------------------------------

/// The requests a client sent: about which entity, to which component, which
/// request, with what bytes.
type Sent = Rc<RefCell<Vec<(u64, String, String, Vec<u8>)>>>;

const SHOP: &str = "enum Fruit { apple, pear }

component Shop {
    var count = 0
    var said = \"\"
    var picked = 0

    on request buy(player: Player, n: int, note: string, fast: bool = false, kind: Fruit? = none, price: float = 1.5) {
        count += n
        said = note
        if fast { picked += 100 }
        if let k = kind { if k == .pear { picked += 10 } }
        if price > 2.0 { picked += 1 }
    }
}

client component ShopHud {
    var sent = false

    on frame {
        if sent { return }
        requests.send(Shop.buy, n: -3, note: \"hi\", kind: .pear, price: 2.5)
        sent = true
    }
}
";

#[test]
fn client_code_sends_a_request_its_handler_reads() {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("shop.pta", SHOP)]));
    let decls = declared(&backend, &linked);
    // The client's frame: one send, about its own entity.
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    client_host(&mut h, &backend, vec![4]);
    let sent: Sent = Rc::default();
    let into = Rc::clone(&sent);
    h.on("manifold:net/requests#send", move |cx, args| {
        into.borrow_mut().push((
            args[0].i64() as u64,
            cx.text(args[1], args[2]),
            cx.text(args[3], args[4]),
            cx.bytes(args[5], args[6]),
        ));
        ok(cx, args)
    });
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    let sent = sent.borrow().clone();
    assert_eq!(sent.len(), 1, "{sent:?}");
    let (subject, component, request, bytes) = &sent[0];
    assert_eq!(*subject, 4, "this machine's handle of its entity");
    assert_eq!(component, "game:shop");
    assert_eq!(request, "buy");
    // -3 zigzag, "hi", false, some(.pear), 2.5.
    let mut want = vec![5, 2, b'h', b'i', 0, 1, 1];
    want.extend(2.5f64.to_le_bytes());
    assert_eq!(*bytes, want);

    // The server: the same bytes, through the handler's decoding.
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("shop")), default_of(&decls, "shop"));
    players_mocks(&mut h, &backend, Vec::new);
    h.on("manifold:core/diagnostics#log", |_, _| Ok(vec![]));
    let mut run = Run::new(&linked, h);
    add_to(&mut run, "patina.request.Shop.buy", bytes);
    assert_eq!(
        run.host().parts[&(4, part("shop"))],
        Bytes::default().int(-3).text("hi").int(11).done()
    );
}

/// `on:` names the entity a request is about: another than the sending component's
/// own (here this machine's player, entity 6, while the sender is on entity 4) goes
/// as that entity's handle (decision-proofs, r6/proofs-1).
#[test]
fn a_request_sent_on_another_entity_is_about_it() {
    let src = SHOP.replace(
        "requests.send(Shop.buy, n: -3, note: \"hi\", kind: .pear, price: 2.5)",
        "requests.send(Shop.buy, n: 1, note: \"me\", on: me)",
    );
    assert!(src.contains("on: me"));
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("shop.pta", &src)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    client_host(&mut h, &backend, vec![4]);
    // `manifold:local_player`: this machine's player is entity 6.
    h.on(
        "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-resource",
        |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let mut me = vec![6u8];
            me.extend([7u8; 16]);
            me.push(9);
            cx.list_at(rp, 1, 4, &me);
            Ok(vec![])
        },
    );
    let sent: Sent = Rc::default();
    let into = Rc::clone(&sent);
    h.on("manifold:net/requests#send", move |cx, args| {
        into.borrow_mut().push((
            args[0].i64() as u64,
            cx.text(args[1], args[2]),
            cx.text(args[3], args[4]),
            cx.bytes(args[5], args[6]),
        ));
        ok(cx, args)
    });
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    let sent = sent.borrow().clone();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(
        sent[0].0, 6,
        "about the entity `on:` names, not the sender's own"
    );
    assert_eq!(
        (sent[0].1.as_str(), sent[0].2.as_str()),
        ("game:shop", "buy")
    );
}

/// A request's values at [`VALUES`], to `name` on entity 4 from player (1, 2).
fn add_to(run: &mut Run<'_>, name: &str, bytes: &[u8]) {
    run.m.mem.ensure(VALUES + bytes.len() as u32 + 8);
    run.m.mem.write(VALUES, bytes).unwrap();
    run.call(
        name,
        &[
            Val::I32(1),
            Val::I64(4),
            Val::I64(40),
            Val::I64(9),
            Val::I64(1),
            Val::I64(2),
            Val::I32(VALUES as i32),
            Val::I32(bytes.len() as i32),
            Val::I32(0),
        ],
    )
    .expect("runs");
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

#[test]
fn a_request_sent_is_named_written_out_and_is_the_mods_own() {
    let shop = SHOP.split("client component").next().unwrap();
    for (send, code) in [
        ("requests.send(\"buy\", n: 1, note: \"x\")", "P0862"),
        ("requests.send(Stall.buy, n: 1, note: \"x\")", "P0863"),
        ("requests.send(Shop.sell, n: 1, note: \"x\")", "P0864"),
        ("requests.send(Shop.buy, n: \"one\", note: \"x\")", "P0"),
    ] {
        let src = format!(
            "{shop}client component Hud {{
    on frame {{
        {send}
    }}
}}
"
        );
        let (got, words) = refused(&src);
        assert!(got.starts_with(code), "{send}: {got} {words}");
    }
    // Server code asks with a function, not a request.
    let src = format!(
        "{shop}component Till {{
    on use(other) {{
        requests.send(Shop.buy, n: 1, note: \"x\")
    }}
}}
"
    );
    assert_eq!(refused(&src).0, "P0860");
}

// ---- I1: screens from scripts (dec:423-433) ------------------------------------------

/// The corpus's catalog with five screens, one about each kind of thing.
fn screen_assets() -> patina_sema::Assets {
    let mut a = assets();
    for (key, about) in [
        ("game:auction", "entity"),
        ("game:book", "me"),
        ("game:party", "team"),
        ("game:chest", "block"),
        ("game:board", "world"),
    ] {
        a.add("screen", key);
        a.add("screen_subject", format!("{key}#{about}"));
    }
    a
}

fn screen_refusal(line: &str) -> (&'static str, String) {
    let backend = backend().expect("an engine");
    let src = format!(
        "component Stall {{
    on request look(player: Player) {{
        {line}
    }}
}}
"
    );
    let b = build_with(&backend, &[("mod.pta", &src)], screen_assets());
    first_error(&b)
}

#[test]
fn a_screen_opened_is_written_out_and_takes_what_it_is_about() {
    for (line, code) in [
        ("player.open_screen(@game:auction)", "P0866"),
        ("player.open_screen(@game:book, on: entity)", "P0867"),
        ("player.open_screen(@game:party)", "P0868"),
        ("player.open_screen(@game:chest)", "P0869"),
        ("let s = @game:book\n        player.open_screen(s)", "P0870"),
    ] {
        let (got, words) = screen_refusal(line);
        assert_eq!(got, code, "{line}: {words}");
    }
}

const STALL: &str = "component Stall {
    var opened = 0

    on request look(player: Player) {
        player.open_screen(@game:auction, on: entity)
        player.open_screen(@game:book)
        if player.has_screen_open(@game:book) { player.close_screen(@game:book) }
        opened += 1
    }
}

component Book {
    var closed = 0

    on screen_closed(player: Player, screen: Screen) {
        closed += 1
    }
}
";

#[test]
fn a_player_is_shown_a_screen_about_an_entity_and_about_them() {
    let backend = backend().expect("an engine");
    let linked = linked(build_with(
        &backend,
        &[("stall.pta", STALL)],
        screen_assets(),
    ));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("stall")), default_of(&decls, "stall"));
    players_mocks(&mut h, &backend, Vec::new);
    h.on("manifold:core/diagnostics#log", |_, _| Ok(vec![]));
    h.on("manifold:ui/screens#open", |cx, args| {
        let rp = args.last().unwrap().i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, 7);
        Ok(vec![])
    });
    h.on("manifold:ui/screens#is-open", |_, _| Ok(vec![Val::I32(1)]));
    h.on("manifold:ui/screens#close", |_, _| Ok(vec![Val::I32(1)]));
    let mut run = Run::new(&linked, h);
    add_to(&mut run, "patina.request.Stall.look", &[]);
    let t = patina_wasm::abi::Types::new(&backend.resolve);
    let iface = format!("manifold:ui/screens@{}", backend.resolved.version);
    let subject = t.param_of(&iface, "open", "subject").unwrap();
    let entity = t.case(&subject, "entity").unwrap() as i32;
    let me = t.case(&subject, "me").unwrap() as i32;
    let text_of = |a: &Val, n: &Val| {
        String::from_utf8_lossy(run.m.mem.read(a.i32() as u32, n.i32() as u32).unwrap())
            .into_owned()
    };
    let host = &run.m.host;
    let opened = host.asked("manifold:ui/screens#open");
    assert_eq!(opened.len(), 2);
    // The player's lasting id, the key, and the subject: the stall by its lasting
    // id, then the player.
    assert_eq!(opened[0].args[..2], [Val::I64(1), Val::I64(2)]);
    assert_eq!(
        text_of(&opened[0].args[2], &opened[0].args[3]),
        "game:auction"
    );
    assert_eq!(opened[0].args[4..6], [Val::I32(entity), Val::I64(40)]);
    assert_eq!(text_of(&opened[1].args[2], &opened[1].args[3]), "game:book");
    assert_eq!(opened[1].args[4], Val::I32(me));
    assert_eq!(host.asked("manifold:ui/screens#is-open").len(), 1);
    let closed = host.asked("manifold:ui/screens#close");
    assert_eq!(closed.len(), 1);
    assert_eq!(text_of(&closed[0].args[2], &closed[0].args[3]), "game:book");
    assert_eq!(
        run.host().parts[&(4, part("stall"))],
        Bytes::default().int(1).done()
    );
}

/// Client code asks whether this machine has a screen open (`screens.is-open-local`,
/// the key alone), and opens or closes it here [decided under the owner's delegation,
/// 2026-12-04]: Circuit's Tab toggle, with nothing kept beside it.
const TOGGLE: &str = "client component Toggle {
    on frame {
        if me.has_screen_open(@game:book) {
            me.close_screen(@game:book)
        } else {
            me.open_screen(@game:book)
        }
    }
}
";

#[test]
fn client_code_asks_whether_this_machine_has_a_screen_open() {
    let backend = backend().expect("an engine");
    let linked = linked(build_with(
        &backend,
        &[("toggle.pta", TOGGLE)],
        screen_assets(),
    ));
    let imports: Vec<String> = linked
        .pir
        .imports
        .iter()
        .map(|i| format!("{}#{}", i.module, i.name))
        .collect();
    assert!(
        imports
            .iter()
            .any(|i| i.contains("ui/screens") && i.ends_with("#is-open-local")),
        "{imports:?}"
    );
    assert!(
        !imports
            .iter()
            .any(|i| i.contains("ui/screens") && i.ends_with("#is-open")),
        "the server's ask is not client code's: {imports:?}"
    );
    let decls = declared(&backend, &linked);
    for (open, closes, opens) in [(1, 1, 0), (0, 0, 1)] {
        let mut h = Scripted::new();
        fresh(&mut h, &decls, 4, true);
        client_host(&mut h, &backend, vec![4]);
        // `manifold:local_player`: this machine's player is entity 4 (its handle, a
        // lasting id and a peer, as postcard writes them).
        h.on(
            "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-resource",
            |cx, args| {
                let rp = args[args.len() - 1].i32() as u32;
                let mut me = vec![4u8];
                me.extend([7u8; 16]);
                me.push(9);
                cx.list_at(rp, 1, 4, &me);
                Ok(vec![])
            },
        );
        let asked: Rc<RefCell<Vec<String>>> = Rc::default();
        let into = Rc::clone(&asked);
        h.on("manifold:ui/screens#is-open-local", move |cx, args| {
            into.borrow_mut().push(cx.text(args[0], args[1]));
            Ok(vec![Val::I32(open)])
        });
        h.on("manifold:ui/screens#close-local", |_, _| {
            Ok(vec![Val::I32(1)])
        });
        h.on("manifold:ui/screens#open-local", |cx, args| {
            let rp = args.last().unwrap().i32() as u32;
            cx.u8(rp, 0);
            Ok(vec![])
        });
        let mut run = Run::new(&linked, h);
        frame(&mut run);
        assert_eq!(*asked.borrow(), ["game:book"], "open: {open}");
        let host = &run.m.host;
        assert_eq!(
            host.asked("manifold:ui/screens#close-local").len(),
            closes,
            "open: {open}"
        );
        assert_eq!(
            host.asked("manifold:ui/screens#open-local").len(),
            opens,
            "open: {open}"
        );
    }
}

#[test]
fn a_screen_closing_is_heard_on_the_players_body() {
    let backend = backend().expect("an engine");
    let linked = linked(build_with(
        &backend,
        &[("stall.pta", STALL)],
        screen_assets(),
    ));
    let decls = declared(&backend, &linked);
    let bit = backend
        .bundle
        .schemas
        .variant("HostEvent", "ScreenClosed")
        .unwrap()
        .index;
    let kinds: Vec<u128> = items(at(&decls, "script.handlers"))
        .iter()
        .map(|h| mask(at(h, "kinds")))
        .collect();
    assert!(kinds.iter().any(|k| k & (1u128 << bit) != 0), "{kinds:?}");
    // One record: `ScreenClosed { peer 9, player (1, 2), "game:book", subject 0,
    // no block, closed by the client }`.
    let mut rec = Vec::new();
    varint(1, &mut rec);
    varint(5, &mut rec);
    varint(u64::from(bit), &mut rec);
    varint(9, &mut rec);
    rec.extend(1u64.to_be_bytes());
    rec.extend(2u64.to_be_bytes());
    varint(9, &mut rec);
    rec.extend(b"game:book");
    varint(0, &mut rec);
    rec.extend([0, 0]);
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("book")), default_of(&decls, "book"));
    players_mocks(&mut h, &backend, || {
        vec![Connected {
            peer: 9,
            high: 1,
            low: 2,
            body: Some((4, 40)),
        }]
    });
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
    let mut run = Run::new(&linked, h);
    run.call("patina.sys.entity", &[Val::I32(1)]).unwrap();
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
    assert_eq!(
        run.host().parts[&(4, part("book"))],
        Bytes::default().int(1).done()
    );
}
