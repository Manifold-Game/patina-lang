//! Engine reach, batch 1, item 5 (`specs/reach-1.md`): `camera` in client code,
//! from the engine's `manifold:camera_view` (P6: client code "reads … the camera").
//! The frame system declares the resource and the mod claims its payload; a frame
//! reads the eye, the directions and the field of view as the engine writes them;
//! server code is refused it (P0859). And a `sync` event's handler declares what
//! client code reads too: the engine fails a run that reads a resource its system
//! didn't declare. Fails without an engine.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

const LOOK: &str = "component Hook {
    sync var at: Vec3? = none
}

client component Look {
    needs hook: Hook

    on frame {
        draw.line(from: camera.position, to: camera.forward)
        if camera.fov > 60deg {
            draw.line(from: camera.up, to: camera.up)
        }
    }
}
";

const EYE: [f64; 3] = [10.5, 64.25, -3.0];
const FORWARD: [f32; 3] = [0.0, 0.5, -1.0];
const UP: [f32; 3] = [0.25, 1.0, 0.0];

/// `manifold:camera_view` as `CameraView`: the eye, the directions, the field of
/// view, then the rest (aspect, viewport, mode, no controller).
fn camera_view(fov: f32) -> Vec<u8> {
    let mut b = Vec::new();
    for x in EYE {
        b.extend(x.to_le_bytes());
    }
    for x in FORWARD.iter().chain(&UP) {
        b.extend(x.to_le_bytes());
    }
    b.extend(fov.to_le_bytes());
    b.extend(1.5f32.to_le_bytes());
    varint(1280, &mut b);
    varint(720, &mut b);
    varint(0, &mut b);
    b.push(0);
    b
}

fn systems_of<'v>(decls: &'v patina_host::Value, side: &str) -> Vec<&'v patina_host::Value> {
    items(at(decls, side))
        .iter()
        .flat_map(|m| items(at(m, "systems")).iter())
        .collect()
}

fn read_set(system: &patina_host::Value) -> Vec<u64> {
    items(at(system, "read_set")).iter().map(uint).collect()
}

fn idx(backend: &patina_manifold::Backend, ty: &str, name: &str) -> u8 {
    backend.bundle.schemas.variant(ty, name).unwrap().index as u8
}

/// A line from `a` to `b` in the fixed style, as the engine's `FrameShape` reads it
/// (as `rope_backend.rs` builds one).
fn line(backend: &patina_manifold::Backend, a: [f64; 3], b: [f64; 3]) -> Vec<u8> {
    let mut out = vec![idx(backend, "FrameShape", "Line")];
    for p in [a, b] {
        out.push(idx(backend, "FramePoint", "At"));
        for x in p {
            out.extend(x.to_le_bytes());
        }
    }
    out.push(idx(backend, "Color", "Srgba8"));
    out.extend([0xc8, 0x9b, 0x5a, 0xff, 0]);
    out.extend(2.0f32.to_le_bytes());
    out.push(idx(backend, "DepthMode", "Occluded"));
    out
}

#[test]
fn the_frame_reads_the_camera_as_the_engine_writes_it() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("look.pta", LOOK)]));
    let decls = declared(&backend, &linked);
    let camera_id = backend.bundle.description.resources["camera_view"].type_id;
    let client = systems_of(&decls, "client");
    assert_eq!(read_set(client[0]), [camera_id], "it reads the camera");
    let claimed: Vec<&str> = items(at(&decls, "payloads"))
        .iter()
        .map(|c| text(at(c, "schema")))
        .collect();
    assert!(claimed.contains(&"camera-view"), "{claimed:?}");

    for (fov, both) in [(1.5f32, true), (0.5, false)] {
        let mut h = Scripted::new();
        fresh(&mut h, &decls, 4, true);
        h.on(
            "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-resource",
            move |cx, args| {
                let rp = args[args.len() - 1].i32() as u32;
                assert_eq!(args[1].i64() as u64, camera_id, "only the camera is read");
                cx.list_at(rp, 1, 4, &camera_view(fov));
                Ok(vec![])
            },
        );
        h.on(
            "manifold:ecs/resource-bundle#[method]resource-bundle-handle.query-entities",
            move |cx, args| {
                let rp = args[args.len() - 1].i32() as u32;
                let p = cx.alloc(&4u64.to_le_bytes());
                cx.u32(rp, p);
                cx.u32(rp + 4, 1);
                Ok(vec![])
            },
        );
        let drawn: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
        let into = Rc::clone(&drawn);
        h.on(
            "manifold:render/world-overlay#draw-frame",
            move |cx, args| {
                into.borrow_mut().push(cx.bytes(args[0], args[1]));
                ok(cx, args)
            },
        );
        let mut run = Run::new(&linked, h);
        const AT: u32 = 3 << 20;
        run.m.mem.ensure(AT + 16);
        run.m.mem.write(AT, &[1, 1]).unwrap();
        run.call(
            "patina.export.start",
            &[
                patina_interp::Val::I32(AT as i32),
                patina_interp::Val::I32(2),
            ],
        )
        .unwrap();
        run.call(
            "patina.export.run_system",
            &[patina_interp::Val::I32(0), patina_interp::Val::I32(1)],
        )
        .unwrap();
        let f = FORWARD.map(f64::from);
        let u = UP.map(f64::from);
        let mut shapes = vec![line(&backend, EYE, f)];
        if both {
            shapes.push(line(&backend, u, u));
        }
        let mut want = vec![shapes.len() as u8];
        for sh in &shapes {
            want.extend(sh);
        }
        assert_eq!(*drawn.borrow(), [want], "fov {fov}");
    }
}

#[test]
fn server_code_has_no_camera() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "peek.pta",
            "component Peek {
    var seen = 0m
    on use(other) {
        seen = camera.position.x
    }
}
",
        )],
    );
    let (code, msg) = first_error(&b);
    assert_eq!(code, "P0859", "{msg}");
    assert!(msg.contains("camera"), "{msg}");
}

const HERO: &str = "component Hero {
    sync var level = 1
    sync(owner) event leveled_up(level: int)
    on use(other) {
        level += 1
        emit leveled_up(level)
    }
}

client component HeroLook {
    needs hero: Hero
    var seen = 0m
    var mine = false
    on hero.leveled_up(level: int) {
        seen = camera.position.y
        let p = me
        mine = p == me
    }
}
";

#[test]
fn a_sync_handler_declares_what_it_reads() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("hero.pta", HERO)]));
    let decls = declared(&backend, &linked);
    let r = &backend.bundle.description.resources;
    let mut want = vec![r["camera_view"].type_id, r["local_player"].type_id];
    want.sort_unstable();
    let synced: Vec<_> = systems_of(&decls, "client")
        .into_iter()
        .filter(|s| text(at(s, "name")) == "patina_synced")
        .collect();
    assert_eq!(synced.len(), 1);
    let mut got = read_set(synced[0]);
    got.sort_unstable();
    assert_eq!(got, want);
}

// ---- What it costs in a mod's bytes -------------------------------------------------

/// The shipped bytes (the component without its two names sections) of `src`.
fn shipped(backend: &std::sync::Arc<patina_manifold::Backend>, src: &str) -> i64 {
    use wasmparser::{Parser, Payload};
    let linked = linked(build(backend, &[("look.pta", src)]));
    let mut names = 0;
    for p in Parser::new(0).parse_all(&linked.core) {
        if let Payload::CustomSection(c) = p.unwrap()
            && c.name() == "name"
        {
            names += c.range().len();
        }
    }
    let mut depth = 0u32;
    for p in Parser::new(0).parse_all(&linked.component) {
        match p.unwrap() {
            Payload::Version { .. } => depth += 1,
            Payload::End(_) => depth -= 1,
            Payload::CustomSection(c) if depth == 1 && c.name() == "component-name" => {
                names += c.range().len()
            }
            _ => {}
        }
    }
    (linked.component.len() - names) as i64
}

fn look(body: &str) -> String {
    format!(
        "component Hook {{\n    sync var at: Vec3? = none\n}}\n\nclient component Look {{\n    needs hook: Hook\n\n    on frame {{\n        if let p = hook.at {{\n            draw.line(from: p, to: {body})\n        }}\n    }}\n}}\n"
    )
}

/// The gates, each the measured bytes plus a tenth, rounded down, set in the commit
/// that measured them (against engine `c9414b931f`).
const GATES: &[(&str, i64)] = &[
    ("camera.position, first", 514),         // measured 468
    ("camera.forward beside position", 152), // measured 139
];

#[test]
fn what_the_camera_costs_in_bytes() {
    let Some(backend) = backend() else { return };
    let base = shipped(&backend, &look("p"));
    let position = shipped(&backend, &look("camera.position"));
    let rows = [
        ("camera.position, first", position - base),
        (
            "camera.forward beside position",
            shipped(&backend, &look("camera.position + camera.forward")) - position,
        ),
    ];
    for (what, bytes) in &rows {
        let gate = GATES.iter().find(|(w, _)| w == what).map(|(_, g)| *g);
        eprintln!("bytes: {what}: {bytes} (gate {gate:?})");
    }
    for (what, bytes) in &rows {
        let Some(gate) = GATES.iter().find(|(w, _)| w == what).map(|(_, g)| *g) else {
            panic!("`{what}` has no gate");
        };
        assert!(
            *bytes <= gate,
            "{what}: {bytes} bytes, over its gate of {gate}"
        );
    }
}

// ---- Before there is a camera ---------------------------------------------------------

const MARK: &str = "component Hook {
    sync var at: Vec3? = none
}

client component Mark {
    needs hook: Hook

    on frame {
        draw.line(from: camera.position, to: camera.position)
        entity.play_cue(@base:door_creak, at: camera.position)
    }
}
";

/// Before this machine has a camera, reading `camera` ends the entity's frame, as
/// `me` and `pointer` do (limits, "`camera` is this machine's camera"): the
/// handler returns at its first read, so nothing is drawn and the sound after it is
/// never asked for. It went on with zeros: a line at the world's origin, and the
/// sound played there.
#[test]
fn before_there_is_a_camera_the_frame_ends() {
    const SOUND: &str = "manifold:render/local-cues#play-sound";
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mark.pta", MARK)]));
    let decls = declared(&backend, &linked);
    let camera_id = backend.bundle.description.resources["camera_view"].type_id;
    let now: Rc<RefCell<Option<Vec<u8>>>> = Rc::default();
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    let shown = Rc::clone(&now);
    h.on(
        "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-resource",
        move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            assert_eq!(args[1].i64() as u64, camera_id, "only the camera is read");
            match &*shown.borrow() {
                Some(bytes) => cx.list_at(rp, 1, 4, bytes),
                None => cx.u8(rp, 0),
            }
            Ok(vec![])
        },
    );
    h.on(
        "manifold:ecs/resource-bundle#[method]resource-bundle-handle.query-entities",
        move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let p = cx.alloc(&4u64.to_le_bytes());
            cx.u32(rp, p);
            cx.u32(rp + 4, 1);
            Ok(vec![])
        },
    );
    let drawn: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let into = Rc::clone(&drawn);
    h.on(
        "manifold:render/world-overlay#draw-frame",
        move |cx, args| {
            into.borrow_mut().push(cx.bytes(args[0], args[1]));
            ok(cx, args)
        },
    );
    h.on(SOUND, |_, _| Ok(vec![patina_interp::Val::I64(1)]));
    let mut run = Run::new(&linked, h);
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + 16);
    run.m.mem.write(AT, &[1, 1]).unwrap();
    run.call(
        "patina.export.start",
        &[
            patina_interp::Val::I32(AT as i32),
            patina_interp::Val::I32(2),
        ],
    )
    .unwrap();
    let frame = |run: &mut Run<'_>| {
        run.call(
            "patina.export.run_system",
            &[patina_interp::Val::I32(0), patina_interp::Val::I32(1)],
        )
        .unwrap();
        run.call("patina.rt.post", &[patina_interp::Val::I32(0)])
            .unwrap();
    };

    // None yet.
    frame(&mut run);
    assert!(
        run.host().asked(SOUND).is_empty(),
        "no sound: {:?}",
        run.host().asked(SOUND)
    );
    assert!(
        drawn.borrow().iter().all(|f| f == &[0]),
        "nothing drawn: {:?}",
        drawn.borrow()
    );
    let before = drawn.borrow().len();

    // The next frame has one: the line and the sound, at the eye.
    *now.borrow_mut() = Some(camera_view(1.0));
    frame(&mut run);
    let mut want = vec![1u8];
    want.extend(line(&backend, EYE, EYE));
    assert_eq!(drawn.borrow()[before..], [want]);
    let sound = run.host().asked(SOUND);
    assert_eq!(sound.len(), 1);
    assert_eq!(sound[0].args[3], patina_interp::Val::F64(EYE[0]));
}

// ---- The camera moved [tier 1] ---------------------------------------------------------

const MODE_CALL: &str = "manifold:render/camera#request-camera-mode";
const POSE_CALL: &str = "manifold:render/camera#request-camera-pose";
const SPEED_CALL: &str = "manifold:render/camera#set-spectator-speed";
const REPORT: &str = "manifold:core/diagnostics#report";

/// `manifold:camera_view` in mode `mode` (`CameraModeWire`'s index).
fn camera_view_in(fov: f32, mode: u64) -> Vec<u8> {
    let mut b = Vec::new();
    for x in EYE {
        b.extend(x.to_le_bytes());
    }
    for x in FORWARD.iter().chain(&UP) {
        b.extend(x.to_le_bytes());
    }
    b.extend(fov.to_le_bytes());
    b.extend(1.5f32.to_le_bytes());
    varint(1280, &mut b);
    varint(720, &mut b);
    varint(mode, &mut b);
    b.push(0);
    b
}

/// What the scripted engine answers a camera call with: none is ok; else the
/// `camera-error` case, and the words of one that carries them.
type Refusal = Rc<RefCell<Option<(u8, Option<&'static str>)>>>;
/// The frames a client's host was told to draw, kept: each frame's buffer.
type Frames = Rc<RefCell<Vec<Vec<u8>>>>;
/// The reports a client's host was made, kept.
type Reports = Rc<RefCell<Vec<String>>>;

/// A client's host with entity 4 in view and the camera `view` shows, which answers
/// each camera call as `refuse` says, keeps the frames drawn and the reports made.
fn camera_host(
    decls: &patina_host::Value,
    camera_id: u64,
    view: &Rc<RefCell<Vec<u8>>>,
    refuse: &Refusal,
) -> (Scripted, Frames, Reports) {
    let mut h = Scripted::new();
    fresh(&mut h, decls, 4, true);
    let shown = Rc::clone(view);
    h.on(
        "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-resource",
        move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            assert_eq!(args[1].i64() as u64, camera_id, "only the camera is read");
            cx.list_at(rp, 1, 4, &shown.borrow());
            Ok(vec![])
        },
    );
    h.on(
        "manifold:ecs/resource-bundle#[method]resource-bundle-handle.query-entities",
        move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let p = cx.alloc(&4u64.to_le_bytes());
            cx.u32(rp, p);
            cx.u32(rp + 4, 1);
            Ok(vec![])
        },
    );
    let drawn: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let into = Rc::clone(&drawn);
    h.on(
        "manifold:render/world-overlay#draw-frame",
        move |cx, args| {
            into.borrow_mut().push(cx.bytes(args[0], args[1]));
            ok(cx, args)
        },
    );
    for call in [MODE_CALL, POSE_CALL, SPEED_CALL] {
        let refuse = Rc::clone(refuse);
        h.on(call, move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            match *refuse.borrow() {
                None => cx.u8(rp, 0),
                Some((case, words)) => {
                    // `result<_, camera-error>`: the error at 4, its words at 8.
                    cx.u8(rp, 1);
                    cx.u8(rp + 4, case);
                    if let Some(w) = words {
                        let p = cx.alloc(w.as_bytes());
                        cx.u32(rp + 8, p);
                        cx.u32(rp + 12, w.len() as u32);
                    }
                }
            }
            Ok(vec![])
        });
    }
    let reported: Rc<RefCell<Vec<String>>> = Rc::default();
    let said = Rc::clone(&reported);
    h.on(REPORT, move |cx, args| {
        said.borrow_mut()
            .push(String::from_utf8(cx.bytes(args[0], args[1])).unwrap());
        Ok(vec![])
    });
    (h, drawn, reported)
}

fn begin(run: &mut Run<'_>) {
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + 16);
    run.m.mem.write(AT, &[1, 1]).unwrap();
    run.call(
        "patina.export.start",
        &[
            patina_interp::Val::I32(AT as i32),
            patina_interp::Val::I32(2),
        ],
    )
    .unwrap();
}

fn one_frame(run: &mut Run<'_>) {
    run.call(
        "patina.export.run_system",
        &[patina_interp::Val::I32(0), patina_interp::Val::I32(1)],
    )
    .unwrap();
    run.call("patina.rt.post", &[patina_interp::Val::I32(0)])
        .unwrap();
}

const MODES: &str = "component Hook {
    sync var at: Vec3? = none
}

client component Modes {
    needs hook: Hook

    on frame {
        draw.line(from: camera.position, to: camera.position)
        if camera.mode == .spectator {
            draw.line(from: camera.up, to: camera.up)
        }
        if camera.mode == .top_down {
            draw.line(from: camera.forward, to: camera.forward)
        }
        if camera.mode == .third_person {
            draw.line(from: camera.up, to: camera.forward)
        }
        if camera.mode == .third_person_front {
            draw.line(from: camera.forward, to: camera.up)
        }
    }
}
";

/// `camera.mode` is the view's mode, each of the engine's five as its own case.
#[test]
fn the_mode_is_read_as_the_engine_writes_it() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("modes.pta", MODES)]));
    let decls = declared(&backend, &linked);
    let camera_id = backend.bundle.description.resources["camera_view"].type_id;
    let f = FORWARD.map(f64::from);
    let u = UP.map(f64::from);
    let second = [
        None,
        Some(line(&backend, u, u)),
        Some(line(&backend, f, f)),
        Some(line(&backend, u, f)),
        Some(line(&backend, f, u)),
    ];
    for (mode, more) in second.into_iter().enumerate() {
        let view = Rc::new(RefCell::new(camera_view_in(1.0, mode as u64)));
        let (h, drawn, _) = camera_host(&decls, camera_id, &view, &Rc::default());
        let mut run = Run::new(&linked, h);
        begin(&mut run);
        one_frame(&mut run);
        let mut shapes = vec![line(&backend, EYE, EYE)];
        shapes.extend(more);
        let mut want = vec![shapes.len() as u8];
        for sh in &shapes {
            want.extend(sh);
        }
        assert_eq!(*drawn.borrow(), [want], "mode {mode}");
    }
}

/// A director that makes one call a frame, the frame's `k`. A refused call ends the
/// frame before `k` is kept, so the next frame makes it again.
const DIRECTOR: &str = "component Hook {
    sync var at: Vec3? = none
}

client component Director {
    needs hook: Hook
    var k = 0

    on frame {
        k += 1
        if k == 1 {
            camera.set_mode(.top_down)
        } else if k == 2 {
            camera.set_mode(.spectator)
        } else if k == 3 {
            camera.set_mode(.first_person)
        } else if k == 4 {
            camera.move_to(camera.position, yaw: 90deg, pitch: -30deg, fov: 70deg, over: 0.5s)
        } else if k == 5 {
            camera.move_to(camera.position, yaw: 0deg, pitch: 0deg, fov: 5deg, over: 20s)
        } else if k == 6 {
            camera.move_to(camera.position, yaw: -90deg, pitch: -90deg)
        } else if k == 7 {
            camera.move_to(camera.position, yaw: 180deg, pitch: 10deg, fov: 200deg)
        } else if k == 8 {
            camera.set_fly_speed(20m/s)
        } else if k == 9 {
            camera.set_fly_speed(5000m/s)
        } else if k == 10 {
            camera.set_mode(.third_person)
        }
    }
}
";

fn rad(deg: f64) -> patina_interp::Val {
    patina_interp::Val::F32(deg.to_radians() as f32)
}

/// Each call as the engine is handed it: the modes by the engine's cases, a pose's
/// eye, angles in radians (yaw 0 north, positive to the left; pitch positive up), the
/// field of view held to 10..150 degrees, the blend in milliseconds held to 10 s, the
/// fly speed held to 1,000. The third-person modes aren't the engine's to be asked:
/// refused with our words, and nothing is asked.
#[test]
fn each_call_reaches_the_engine_as_exact_values() {
    use patina_interp::Val::{F32, F64, I32};
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("director.pta", DIRECTOR)]));
    let decls = declared(&backend, &linked);
    let camera_id = backend.bundle.description.resources["camera_view"].type_id;
    let view = Rc::new(RefCell::new(camera_view_in(1.0, 1)));
    let (h, _, reported) = camera_host(&decls, camera_id, &view, &Rc::default());
    let mut run = Run::new(&linked, h);
    begin(&mut run);
    for _ in 0..11 {
        one_frame(&mut run);
    }
    let mut args = |call: &str| -> Vec<Vec<patina_interp::Val>> {
        run.host()
            .asked(call)
            .iter()
            .map(|a| a.args[..a.args.len() - 1].to_vec())
            .collect()
    };
    let case = |c: &str| {
        let order = ["first-person", "spectator", "top-down"];
        I32(order.iter().position(|x| *x == c).unwrap() as i32)
    };
    assert_eq!(
        args(MODE_CALL),
        [
            vec![case("top-down")],
            vec![case("spectator")],
            vec![case("first-person")]
        ]
    );
    let [x, y, z] = EYE.map(F64);
    assert_eq!(
        args(POSE_CALL),
        [
            vec![x, y, z, rad(90.0), rad(-30.0), I32(1), rad(70.0), I32(500)],
            vec![x, y, z, rad(0.0), rad(0.0), I32(1), rad(10.0), I32(10_000)],
            vec![x, y, z, rad(-90.0), rad(-90.0), I32(0), F32(0.0), I32(0)],
            vec![x, y, z, rad(180.0), rad(10.0), I32(1), rad(150.0), I32(0)],
        ]
    );
    assert_eq!(args(SPEED_CALL), [vec![F32(20.0)], vec![F32(1000.0)]]);
    // The third-person ask, refused here each frame from the tenth, with its line.
    let said = reported.borrow();
    assert_eq!(said.len(), 2, "{said:?}");
    assert_eq!(
        said[0],
        "the camera's mode wasn't set: a third-person mode is the player's to choose; code asks for `.first_person`, `.spectator` or `.top_down`"
    );
}

/// The engine's yaw against the language's directions: a camera turned 90deg looks
/// west. The engine's forward for a yaw (`manifold:render/camera`: 0 looks along -Z,
/// positive turns left) worked out from the value it is handed.
#[test]
fn yaw_ninety_looks_west() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("director.pta", DIRECTOR)]));
    let decls = declared(&backend, &linked);
    let camera_id = backend.bundle.description.resources["camera_view"].type_id;
    let view = Rc::new(RefCell::new(camera_view_in(1.0, 1)));
    let (h, _, _) = camera_host(&decls, camera_id, &view, &Rc::default());
    let mut run = Run::new(&linked, h);
    begin(&mut run);
    for _ in 0..4 {
        one_frame(&mut run);
    }
    let asked = run.host().asked(POSE_CALL);
    let patina_interp::Val::F32(yaw) = asked[0].args[3] else {
        panic!("{:?}", asked[0].args)
    };
    // Turning left from -Z (north) by `yaw`: x = -sin(yaw), z = -cos(yaw).
    let (x, z) = (-(yaw.sin()), -(yaw.cos()));
    assert!((x - -1.0).abs() < 1e-6 && z.abs() < 1e-6, "({x}, {z})");
    // West is -X in the language (`Vec3.west`).
}

/// A camera that looks along `forward`, in spectator: [`camera_view_in`]'s, turned.
fn view_looking(forward: [f32; 3]) -> Vec<u8> {
    let mut b = camera_view_in(1.0, 1);
    for (k, x) in forward.iter().enumerate() {
        b[24 + 4 * k..28 + 4 * k].copy_from_slice(&x.to_le_bytes());
    }
    b
}

const LOOKER: &str = "component Hook {
    sync var at: Vec3? = none
}

client component Looker {
    needs hook: Hook
    var k = 0

    on frame {
        k += 1
        if k == 1 {
            camera.move_to(camera.position, pitch: -30deg)
        } else if k == 2 {
            camera.move_to(camera.position, yaw: 90deg, fov: 70deg)
        } else {
            camera.move_to(camera.position)
        }
    }
}
";

/// A `yaw` or `pitch` left out of `camera.move_to` keeps the camera's own, worked out
/// by the compiled code from where it looks this frame: the engine is handed the
/// angles it would look along `forward` with (yaw 0 along -Z, turning left; pitch
/// up), to the last bits of an `f32`, whichever way it faces.
#[test]
fn an_angle_left_out_keeps_the_cameras_own() {
    use patina_interp::Val::{F32, I32};
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("looker.pta", LOOKER)]));
    let decls = declared(&backend, &linked);
    let camera_id = backend.bundle.description.resources["camera_view"].type_id;
    let view = Rc::new(RefCell::new(camera_view_in(1.0, 1)));
    let (h, _, reported) = camera_host(&decls, camera_id, &view, &Rc::default());
    let mut run = Run::new(&linked, h);
    begin(&mut run);
    one_frame(&mut run);
    one_frame(&mut run);
    let looks: [(f64, f64); 8] = [
        (0.0, 0.0),
        (30.0, -30.0),
        (90.0, 45.0),
        (135.0, -60.0),
        (-45.0, 10.0),
        (-120.0, -89.0),
        (179.0, 0.0),
        (-90.0, 80.0),
    ];
    for (yaw, pitch) in looks {
        let (y, p) = (yaw.to_radians(), pitch.to_radians());
        let forward = [
            (-y.sin() * p.cos()) as f32,
            p.sin() as f32,
            (-y.cos() * p.cos()) as f32,
        ];
        *view.borrow_mut() = view_looking(forward);
        one_frame(&mut run);
    }
    assert!(reported.borrow().is_empty(), "{:?}", reported.borrow());
    let asked = run.host().asked(POSE_CALL);
    assert_eq!(asked.len(), 2 + looks.len());
    let angles = |k: usize| match (&asked[k].args[3], &asked[k].args[4]) {
        (F32(y), F32(p)) => (f64::from(*y), f64::from(*p)),
        a => panic!("{a:?}"),
    };
    // The view's own forward, (0, 0.5, -1): north, tilted up by atan(1/2).
    assert_eq!(asked[0].args[3..5], [F32(0.0), rad(-30.0)]);
    assert_eq!(asked[1].args[3], rad(90.0));
    let (_, pitch) = angles(1);
    assert!((pitch - 0.5f64.atan()).abs() < 1e-6, "{pitch}");
    assert_eq!(asked[1].args[5..7], [I32(1), rad(70.0)]);
    for (k, (yaw, pitch)) in looks.into_iter().enumerate() {
        let (y, p) = angles(2 + k);
        assert!(
            (y - yaw.to_radians()).abs() < 1e-6 && (p - pitch.to_radians()).abs() < 1e-6,
            "({yaw}, {pitch}) came back as ({}, {})",
            y.to_degrees(),
            p.to_degrees()
        );
    }
}

const MOVER: &str = "component Hook {
    sync var at: Vec3? = none
}

client component Mover {
    needs hook: Hook

    on frame {
        camera.move_to(camera.position, yaw: 0deg, pitch: 0deg)
        draw.line(from: camera.position, to: camera.position)
    }
}
";

/// Each way the engine refuses a pose: the reason in the script log, the engine's
/// words after it for `invalid`, and the frame ends at the call (its line isn't
/// drawn). Accepted, the line is drawn.
#[test]
fn a_refused_call_says_why_and_ends_the_frame() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mover.pta", MOVER)]));
    let decls = declared(&backend, &linked);
    let camera_id = backend.bundle.description.resources["camera_view"].type_id;
    let view = Rc::new(RefCell::new(camera_view_in(1.0, 1)));
    let refuse: Refusal = Rc::default();
    let (h, drawn, reported) = camera_host(&decls, camera_id, &view, &refuse);
    let mut run = Run::new(&linked, h);
    begin(&mut run);
    let cases: [(u8, Option<&str>, &str); 5] = [
        (
            0,
            None,
            "the camera wasn't moved: the engine refused it (not-controller): another mod's exclusive input context holds the input, and with it the camera",
        ),
        (
            1,
            None,
            "the camera wasn't moved: the engine refused it (first-person): the camera follows the body in first person: ask for `.spectator` or `.top_down` first",
        ),
        (
            2,
            Some("yaw/pitch"),
            "the camera wasn't moved: the engine refused it (invalid): a value out of range: yaw/pitch",
        ),
        (
            3,
            None,
            "the camera wasn't moved: the engine refused it (wrong-side): it was asked on the server",
        ),
        (
            4,
            None,
            "the camera wasn't moved: the engine refused it (outside-system): it was asked outside one of the mod's client systems",
        ),
    ];
    for (k, (case, words, said)) in cases.into_iter().enumerate() {
        *refuse.borrow_mut() = Some((case, words));
        one_frame(&mut run);
        assert_eq!(reported.borrow().len(), k + 1);
        assert_eq!(reported.borrow()[k], said);
        assert!(
            drawn.borrow().iter().all(|f| f == &[0]),
            "{said}: nothing drawn: {:?}",
            drawn.borrow()
        );
    }
    *refuse.borrow_mut() = None;
    one_frame(&mut run);
    let mut want = vec![1u8];
    want.extend(line(&backend, EYE, EYE));
    assert_eq!(drawn.borrow().last(), Some(&want));
    assert_eq!(reported.borrow().len(), 5);
}

/// The fly speed's and the mode's refusals say so too.
#[test]
fn a_refused_mode_or_speed_says_why() {
    let Some(backend) = backend() else { return };
    let src = "component Hook {
    sync var at: Vec3? = none
}

client component Flier {
    needs hook: Hook

    on frame {
        camera.set_mode(.spectator)
        camera.set_fly_speed(0m/s)
    }
}
";
    let linked = linked(build(&backend, &[("flier.pta", src)]));
    let decls = declared(&backend, &linked);
    let camera_id = backend.bundle.description.resources["camera_view"].type_id;
    let view = Rc::new(RefCell::new(camera_view_in(1.0, 1)));
    let refuse: Refusal = Rc::new(RefCell::new(Some((0, None))));
    let (h, _, reported) = camera_host(&decls, camera_id, &view, &refuse);
    let mut run = Run::new(&linked, h);
    begin(&mut run);
    one_frame(&mut run);
    *refuse.borrow_mut() = None;
    one_frame(&mut run);
    // The engine refuses a speed not above 0 (`invalid("blocks-per-second")`).
    *refuse.borrow_mut() = Some((2, Some("blocks-per-second")));
    one_frame(&mut run);
    let said = reported.borrow();
    assert_eq!(
        *said,
        [
            "the camera's mode wasn't set: the engine refused it (not-controller): another mod's exclusive input context holds the input, and with it the camera",
            "the camera's mode wasn't set: the engine refused it (invalid): a value out of range: blocks-per-second",
        ]
    );
    // The first frame ended at the mode: no speed was asked; the second asked both.
    assert_eq!(run.host().asked(SPEED_CALL).len(), 1);
}

/// Server code moves no camera (P0859, as for reading it).
#[test]
fn server_code_moves_no_camera() {
    let Some(backend) = backend() else { return };
    for call in [
        "camera.set_mode(.top_down)",
        "camera.move_to(other.position, yaw: 0deg, pitch: 0deg)",
        "camera.set_fly_speed(2m/s)",
        "let m = camera.mode",
    ] {
        let src = format!("component Peek {{\n    on use(other) {{\n        {call}\n    }}\n}}\n");
        let b = build(&backend, &[("peek.pta", &src)]);
        let (code, msg) = first_error(&b);
        assert_eq!(code, "P0859", "{call}: {msg}");
    }
}

/// An engine without camera control (`camera_control`, and its three members): a mod
/// that moves the camera isn't built, and says why; one that reads its mode builds.
#[test]
fn an_engine_without_camera_control_builds_no_mod_that_moves_it() {
    let Some(engine) = engine() else { return };
    let mut bundle =
        patina_host::HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
    bundle
        .description
        .features
        .insert("camera_control".into(), false);
    let camera = bundle
        .description
        .kinds
        .get_mut("Camera")
        .expect("the host's Camera");
    for m in ["set_mode", "set_pose", "set_fly_speed"] {
        assert!(
            camera.members.remove(m).is_some(),
            "this engine has `Camera.{m}`"
        );
    }
    let backend = std::sync::Arc::new(patina_manifold::Backend::new(bundle).expect("a backend"));
    let said: Vec<String> = build(&backend, &[("mover.pta", MOVER)])
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.message.clone())
        .collect();
    assert_eq!(said.len(), 1, "{said:#?}");
    assert!(
        said[0].contains(
            "this engine gives client code no way to move the camera (`camera_control`): `camera.set_mode`, `move_to` and `set_fly_speed` aren't built against it"
        ),
        "{said:#?}"
    );
    linked(build(&backend, &[("modes.pta", MODES)]));
}
