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
