//! Tier 1: a ray from client code, `camera.trace(toward:, within:, hits:)` and
//! `pointer.entity(within:)`, over the engine's `world-overlay.raycast`
//! (`Client.trace`, feature `client_raycast`).
//!
//! - `camera.trace` casts from the camera's eye along `toward` made one long, held
//!   to 4,096 blocks, entities included unless `hits` is `.blocks`, overlays never;
//!   its `Hit` is a server trace's: the point along the ray, the distance, and the
//!   entity by this machine's handle, which is what `entity` is in client code;
//! - `pointer.entity` casts along the pointer's ray and gives the entity when the
//!   nearest hit is one: `pointer.entity(within: 100m) == entity`;
//! - a block hit has no entity, `.entities` gives none for a block nearer, and no
//!   hit is none; a zero direction asks the engine nothing;
//! - server code is refused both (P0859), and an engine without `client_raycast`
//!   builds no mod that casts one.
//!
//! Fails without an engine.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_host::Value;
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::Backend;
use review_backend_support::*;

const READ: &str = "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-resource";
const QUERY: &str = "manifold:ecs/resource-bundle#[method]resource-bundle-handle.query-entities";
const DRAW: &str = "manifold:render/world-overlay#draw-frame";
const CAST: &str = "manifold:render/world-overlay#raycast";

const EYE: [f64; 3] = [10.5, 64.25, -3.0];
const FORWARD: [f32; 3] = [0.0, 0.6, -0.8];
const UP: [f32; 3] = [0.0, 0.8, 0.6];
const P_ORIGIN: [f32; 3] = [4.5, 70.0, 2.25];
const P_DIR: [f32; 3] = [0.0, -1.0, 0.0];

/// `manifold:camera_view`: the eye, the directions, the field of view, then the rest.
fn camera_view() -> Vec<u8> {
    let mut b = Vec::new();
    for x in EYE {
        b.extend(x.to_le_bytes());
    }
    for x in FORWARD.iter().chain(&UP) {
        b.extend(x.to_le_bytes());
    }
    b.extend(1.0f32.to_le_bytes());
    b.extend(1.5f32.to_le_bytes());
    varint(1280, &mut b);
    varint(720, &mut b);
    varint(0, &mut b);
    b.push(0);
    b
}

/// `manifold:pointer_view`, by the engine's description of it.
fn pointer_view(backend: &Backend) -> Vec<u8> {
    let f32s = |a: &[f32]| Value::list(a.iter().map(|x| Value::F32(*x)));
    patina_host::value::encode_payload(
        &backend.bundle.schemas,
        "pointer-view",
        &Value::record([
            ("buttons_held", Value::Uint(0)),
            ("buttons_pressed", Value::Uint(0)),
            ("buttons_released", Value::Uint(0)),
            ("wheel", f32s(&[0.0, 0.0])),
            ("modifiers", Value::Uint(0)),
            ("cursor_px", f32s(&[640.0, 360.0])),
            ("cursor_free", Value::Bool(true)),
            ("over_viewport", Value::Bool(true)),
            ("ray_origin", f32s(&P_ORIGIN)),
            ("ray_dir", f32s(&P_DIR)),
            ("hit", Value::none()),
        ]),
    )
    .expect("the engine's `pointer-view` encodes")
}

/// What the engine's ray hit first, as its `RayHit` encodes it.
#[derive(Clone, Copy, Debug)]
enum Hit {
    Block(f32),
    Entity(u64, u64, f32),
    Overlay(f32),
}

/// One raycast as the engine was asked it: origin, direction, max, and the two
/// flags (overlays, entities).
#[derive(Clone, Debug, PartialEq)]
struct Cast {
    origin: [f64; 3],
    dir: [f32; 3],
    max: f32,
    overlays: i32,
    entities: i32,
}

type Answers = Rc<RefCell<Vec<Option<Hit>>>>;
/// The raycasts a client's host was asked for, kept.
type Casts = Rc<RefCell<Vec<Cast>>>;
/// What a client's host was told to draw, kept: each frame's buffer.
type Drawn = Rc<RefCell<Vec<Vec<u8>>>>;
/// A ray case: what the two raycasts answer, and what is drawn.
type RayCase = ([Option<Hit>; 2], Vec<Vec<u8>>);

/// A client's host with entity 4 in view, the camera and the pointer shown (or no
/// camera), each raycast answered with the next of `answers` and kept.
fn client(
    backend: &Backend,
    linked: &patina_manifold::Linked,
    camera: bool,
    answers: &Answers,
) -> (Scripted, Casts, Drawn) {
    let decls = declared(backend, linked);
    let r = &backend.bundle.description.resources;
    let (camera_id, pointer_id) = (r["camera_view"].type_id, r["pointer_view"].type_id);
    let pointer = pointer_view(backend);
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    h.on(READ, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let id = args[1].i64() as u64;
        if id == camera_id && camera {
            cx.list_at(rp, 1, 4, &camera_view());
        } else if id == pointer_id {
            cx.list_at(rp, 1, 4, &pointer);
        } else if id == camera_id {
            cx.u8(rp, 0);
        } else {
            panic!("read resource {id}");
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
    let drawn: Drawn = Rc::default();
    let into = Rc::clone(&drawn);
    h.on(DRAW, move |cx, args| {
        into.borrow_mut().push(cx.bytes(args[0], args[1]));
        ok(cx, args)
    });
    let casts: Casts = Rc::default();
    let kept = Rc::clone(&casts);
    let next = Rc::clone(answers);
    let schemas = backend.bundle.schemas.clone();
    h.on(CAST, move |cx, args| {
        let f32_of = |v: &Val| match v {
            Val::F32(x) => *x,
            other => panic!("an f32, found {other:?}"),
        };
        let f64_of = |v: &Val| match v {
            Val::F64(x) => *x,
            other => panic!("an f64, found {other:?}"),
        };
        kept.borrow_mut().push(Cast {
            origin: [f64_of(&args[0]), f64_of(&args[1]), f64_of(&args[2])],
            dir: [f32_of(&args[3]), f32_of(&args[4]), f32_of(&args[5])],
            max: f32_of(&args[6]),
            overlays: args[7].i32(),
            entities: args[8].i32(),
        });
        let rp = args[args.len() - 1].i32() as u32;
        let answer = next.borrow_mut().remove(0);
        match answer {
            None => cx.u8(rp, 0),
            Some(hit) => cx.list_at(rp, 1, 4, &encode(&schemas, hit)),
        }
        Ok(vec![])
    });
    (h, casts, drawn)
}

fn encode(schemas: &patina_host::schema::Schemas, hit: Hit) -> Vec<u8> {
    let ints = |a: &[i64]| Value::list(a.iter().map(|n| Value::Int(*n)));
    let f32s = |a: &[f32]| Value::list(a.iter().map(|x| Value::F32(*x)));
    let v = match hit {
        Hit::Block(d) => Value::variant(
            "Block",
            Value::record([
                ("pos", ints(&[-300, 70, 1_000_000])),
                ("normal", ints(&[0, -1, 0])),
                ("value", Value::Uint(70_000)),
                ("distance", Value::F32(d)),
            ]),
        ),
        Hit::Entity(e, id, d) => Value::variant(
            "Entity",
            Value::record([
                ("entity", Value::Uint(e)),
                ("id", Value::Uint(id)),
                ("distance", Value::F32(d)),
            ]),
        ),
        Hit::Overlay(d) => Value::variant(
            "Overlay",
            Value::record([
                ("node", Value::Uint(3)),
                ("normal", f32s(&[0.0, 1.0, 0.0])),
                ("distance", Value::F32(d)),
            ]),
        ),
    };
    patina_host::value::encode_payload(schemas, "ray-hit", &v)
        .expect("the engine's `ray-hit` encodes")
}

/// The mod started on a player's machine.
fn start(run: &mut Run<'_>) {
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + 16);
    run.m.mem.write(AT, &[1, 1]).unwrap();
    run.call("patina.export.start", &[Val::I32(AT as i32), Val::I32(2)])
        .unwrap();
}

fn frame(run: &mut Run<'_>) {
    run.call("patina.export.run_system", &[Val::I32(0), Val::I32(1)])
        .unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

fn idx(backend: &Backend, ty: &str, name: &str) -> u8 {
    backend.bundle.schemas.variant(ty, name).unwrap().index as u8
}

/// A line from `a` to `b` in the fixed style, as the engine's `FrameShape` reads it.
fn line(backend: &Backend, a: [f64; 3], b: [f64; 3]) -> Vec<u8> {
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

fn frame_of(shapes: &[Vec<u8>]) -> Vec<u8> {
    let mut want = vec![shapes.len() as u8];
    for sh in shapes {
        want.extend(sh);
    }
    want
}

/// A direction made one long, in `f64`s, as the compiled code makes it.
fn unit(d: [f64; 3]) -> [f64; 3] {
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    d.map(|x| x / len)
}

fn as_f32(d: [f64; 3]) -> [f32; 3] {
    d.map(|x| x as f32)
}

// ---- A frame that asks what it looks at, and what the pointer is on -------------------

const SIGHT: &str = "component Hook {
    sync var at: Vec3? = none
}

client component Sight {
    needs hook: Hook

    on frame {
        if let hit = camera.trace(toward: camera.forward, within: 60m) {
            draw.line(from: hit.point, to: camera.position)
            if hit.entity == entity {
                draw.line(from: camera.up, to: camera.up)
            }
            if hit.distance > 5m {
                draw.line(from: camera.forward, to: camera.forward)
            }
        }
        if pointer.entity(within: 100m) == entity {
            draw.line(from: pointer.origin, to: pointer.origin)
        }
    }
}
";

/// Each frame casts the camera's ray, then the pointer's: the eye and the forward
/// made one long, 60 blocks, entities in and overlays out; then the pointer's
/// origin and direction, 100 blocks. The hit's point is the eye plus the direction
/// times the distance; its entity is the component's own when the engine names
/// entity 4 by its handle (its durable id is not what client code compares), and
/// not when it names another or hits a block; no hit draws nothing of it.
#[test]
fn a_frame_casts_from_the_eye_and_along_the_pointer() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("sight.pta", SIGHT)]));
    let decls = declared(&backend, &linked);
    let r = &backend.bundle.description.resources;
    let mut want_reads = vec![r["camera_view"].type_id, r["pointer_view"].type_id];
    want_reads.sort_unstable();
    let client_systems: Vec<&Value> = items(at(&decls, "client"))
        .iter()
        .flat_map(|m| items(at(m, "systems")).iter())
        .collect();
    let mut reads: Vec<u64> = items(at(client_systems[0], "read_set"))
        .iter()
        .map(uint)
        .collect();
    reads.sort_unstable();
    assert_eq!(
        reads, want_reads,
        "the frame reads the camera and the pointer"
    );

    let answers: Answers = Rc::default();
    let (h, casts, drawn) = client(&backend, &linked, true, &answers);
    let mut run = Run::new(&linked, h);
    start(&mut run);
    let f = FORWARD.map(f64::from);
    let u = UP.map(f64::from);
    let p = P_ORIGIN.map(f64::from);
    let along = unit(f);
    let at_dist = |d: f32| {
        let d = f64::from(d);
        [0, 1, 2].map(|k| EYE[k] + along[k] * d)
    };
    let cases: Vec<RayCase> = vec![
        // Its own entity, further than 5 m; the pointer on it too.
        (
            [Some(Hit::Entity(4, 0, 5.5)), Some(Hit::Entity(4, 0, 9.0))],
            vec![
                line(&backend, at_dist(5.5), EYE),
                line(&backend, u, u),
                line(&backend, f, f),
                line(&backend, p, p),
            ],
        ),
        // The durable id the engine names is not compared.
        (
            [Some(Hit::Entity(4, 77, 2.0)), Some(Hit::Entity(4, 77, 2.0))],
            vec![
                line(&backend, at_dist(2.0), EYE),
                line(&backend, u, u),
                line(&backend, p, p),
            ],
        ),
        // Another entity: neither is this one.
        (
            [Some(Hit::Entity(9, 0, 3.0)), Some(Hit::Entity(9, 0, 3.0))],
            vec![line(&backend, at_dist(3.0), EYE)],
        ),
        // A block: a hit with no entity; the pointer on no entity.
        (
            [Some(Hit::Block(7.25)), Some(Hit::Block(1.0))],
            vec![line(&backend, at_dist(7.25), EYE), line(&backend, f, f)],
        ),
        // Nothing, and an overlay (never asked for): no hit either.
        ([None, Some(Hit::Overlay(1.0))], vec![]),
    ];
    for (k, (answer, shapes)) in cases.into_iter().enumerate() {
        *answers.borrow_mut() = answer.to_vec();
        casts.borrow_mut().clear();
        drawn.borrow_mut().clear();
        frame(&mut run);
        assert!(answers.borrow().is_empty(), "case {k}: two rays a frame");
        assert_eq!(
            *casts.borrow(),
            [
                Cast {
                    origin: EYE,
                    dir: as_f32(along),
                    max: 60.0,
                    overlays: 0,
                    entities: 1,
                },
                Cast {
                    origin: p,
                    dir: P_DIR,
                    max: 100.0,
                    overlays: 0,
                    entities: 1,
                },
            ],
            "case {k}"
        );
        // A frame that draws nothing sends no frame.
        let want: Vec<Vec<u8>> = if shapes.is_empty() {
            vec![]
        } else {
            vec![frame_of(&shapes)]
        };
        assert_eq!(*drawn.borrow(), want, "case {k}");
    }
}

// ---- Each call's function, asked directly ---------------------------------------------

const BOTH: &str = "component Hook {
    sync var at: Vec3? = none
}

client component Both {
    needs hook: Hook

    on frame {
        if let hit = camera.trace(toward: camera.forward, within: 60m, hits: .blocks) {
            draw.line(from: hit.point, to: hit.point)
        }
        if let e = pointer.entity(within: 100m) {
            draw.line(from: pointer.origin, to: pointer.origin)
        }
    }
}
";

fn trace(run: &mut Run<'_>, toward: [f64; 3], within: f64, hits: i32) -> Vec<Val> {
    let mut args: Vec<Val> = toward.iter().map(|x| Val::F64(*x)).collect();
    args.extend([Val::F64(within), Val::I32(hits)]);
    run.call("patina.client.camera.trace", &args)
        .unwrap_or_else(|e| panic!("camera.trace: {e:?}"))
}

fn no_hit() -> Vec<Val> {
    let mut v = vec![Val::I32(0)];
    v.extend([Val::F64(0.0); 4]);
    v.extend([Val::I32(0), Val::I64(0), Val::I64(0)]);
    v.extend(no_normal_or_block());
    v
}

/// A client hit's normal, block and region: none read, so zero and none (P5; the
/// region since the owner's decision 6).
fn no_normal_or_block() -> Vec<Val> {
    let mut v = vec![Val::F64(0.0); 3];
    v.extend([Val::I32(0), Val::I64(0), Val::I64(0), Val::I64(0)]);
    v.extend([Val::I32(0), Val::I32(0), Val::I32(0)]);
    v
}

/// `within` is held to 0..4,096 blocks; `toward` is made one long, whatever its
/// length, and a zero one asks nothing; `.blocks` leaves entities out, `.entities`
/// gives none for a block nearer, `.anything` takes either; the pointer's entity
/// is its handle twice, as client code's entities are.
#[test]
fn each_call_holds_its_distance_and_reads_its_hit() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("both.pta", BOTH)]));
    let answers: Answers = Rc::default();
    let (h, casts, _) = client(&backend, &linked, true, &answers);
    let mut run = Run::new(&linked, h);
    start(&mut run);
    let (blocks, entities, anything) = (0, 1, 2);

    // Held distances, and a direction of any length.
    for (within, max) in [(60.0, 60.0f32), (10_000.0, 4_096.0), (-5.0, 0.0)] {
        *answers.borrow_mut() = vec![None];
        casts.borrow_mut().clear();
        assert_eq!(
            trace(&mut run, [0.0, 0.0, -8.0], within, anything),
            no_hit()
        );
        assert_eq!(casts.borrow()[0].max, max, "within {within}");
        assert_eq!(casts.borrow()[0].dir, [0.0, 0.0, -1.0]);
    }
    // A zero direction: no ray, and the engine is asked nothing.
    casts.borrow_mut().clear();
    assert_eq!(trace(&mut run, [0.0, 0.0, 0.0], 60.0, anything), no_hit());
    assert!(casts.borrow().is_empty());

    // What it may hit.
    let block = |d: f32| {
        let mut v = vec![Val::I32(1)];
        v.extend([
            Val::F64(EYE[0]),
            Val::F64(EYE[1] - f64::from(d)),
            Val::F64(EYE[2]),
            Val::F64(f64::from(d)),
        ]);
        v.extend([Val::I32(0), Val::I64(0), Val::I64(0)]);
        v.extend(no_normal_or_block());
        v
    };
    let entity = |e: i64, d: f32| {
        let mut v = vec![Val::I32(1)];
        v.extend([
            Val::F64(EYE[0]),
            Val::F64(EYE[1] - f64::from(d)),
            Val::F64(EYE[2]),
            Val::F64(f64::from(d)),
        ]);
        v.extend([Val::I32(1), Val::I64(e), Val::I64(e)]);
        v.extend(no_normal_or_block());
        v
    };
    let down = [0.0, -2.0, 0.0];
    for (hits, flag, answer, want) in [
        (blocks, 0, Hit::Block(3.5), block(3.5)),
        (anything, 1, Hit::Block(3.5), block(3.5)),
        (anything, 1, Hit::Entity(12, 1200, 2.5), entity(12, 2.5)),
        (entities, 1, Hit::Entity(12, 0, 2.5), entity(12, 2.5)),
        (entities, 1, Hit::Block(3.5), no_hit()),
    ] {
        *answers.borrow_mut() = vec![Some(answer)];
        casts.borrow_mut().clear();
        assert_eq!(trace(&mut run, down, 60.0, hits), want, "{hits} {answer:?}");
        assert_eq!(casts.borrow()[0].entities, flag, "{hits}");
        assert_eq!(casts.borrow()[0].overlays, 0);
    }

    // The pointer's entity, and none for anything else.
    for (answer, want) in [
        (
            Some(Hit::Entity(12, 1200, 2.5)),
            vec![Val::I32(1), Val::I64(12), Val::I64(12)],
        ),
        (
            Some(Hit::Block(1.0)),
            vec![Val::I32(0), Val::I64(0), Val::I64(0)],
        ),
        (None, vec![Val::I32(0), Val::I64(0), Val::I64(0)]),
    ] {
        *answers.borrow_mut() = vec![answer];
        casts.borrow_mut().clear();
        let got = run
            .call("patina.client.pointer.entity", &[Val::F64(30.0)])
            .unwrap();
        assert_eq!(got, want, "{answer:?}");
        let c = &casts.borrow()[0];
        assert_eq!((c.max, c.entities, c.overlays), (30.0, 1, 0));
        assert_eq!(c.origin, P_ORIGIN.map(f64::from));
    }
}

/// Before this machine has a camera, `camera.trace` gives none without asking the
/// engine, and the frame ends, as a read of `camera` does.
#[test]
fn before_there_is_a_camera_no_ray_is_cast() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("sight.pta", SIGHT)]));
    let answers: Answers = Rc::default();
    let (h, casts, drawn) = client(&backend, &linked, false, &answers);
    let mut run = Run::new(&linked, h);
    start(&mut run);
    frame(&mut run);
    assert!(casts.borrow().is_empty(), "{:?}", casts.borrow());
    assert!(
        drawn.borrow().iter().all(|f| f == &[0]),
        "nothing drawn: {:?}",
        drawn.borrow()
    );
}

// ---- Server code has none; an engine without the ray ----------------------------------

#[test]
fn server_code_casts_no_client_ray() {
    let Some(backend) = backend() else { return };
    for (read, word) in [
        (
            "camera.trace(toward: Vec3(x: 0, y: -1, z: 0), within: 8m)",
            "`camera`",
        ),
        ("pointer.entity(within: 8m)", "`pointer`"),
    ] {
        let src = format!(
            "component Peek {{\n    var uses = 0\n    on use(other) {{\n        let seen = {read}\n        uses += 1\n    }}\n}}\n"
        );
        let b = build(&backend, &[("peek.pta", &src)]);
        let (code, msg) = first_error(&b);
        assert_eq!(code, "P0859", "{read}: {msg}");
        assert!(msg.contains(word), "{read}: {msg}");
    }
}

/// An engine without `client_raycast` (and its `Client.trace`): a mod that casts a
/// ray from client code isn't built, and says why; one that reads the camera builds.
#[test]
fn an_engine_without_the_ray_builds_no_mod_that_casts_one() {
    let Some(engine) = engine() else { return };
    let mut bundle =
        patina_host::HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
    bundle
        .description
        .features
        .insert("client_raycast".into(), false);
    let had = bundle
        .description
        .types
        .get_mut("Client")
        .expect("the host's Client")
        .members
        .remove("trace");
    assert!(had.is_some(), "this engine has `Client.trace`");
    let backend = std::sync::Arc::new(Backend::new(bundle).expect("a backend"));
    let said: Vec<String> = build(&backend, &[("sight.pta", SIGHT)])
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.message.clone())
        .collect();
    assert_eq!(said.len(), 1, "{said:#?}");
    assert!(
        said[0].contains(
            "this engine gives client code no ray (`client_raycast`): `camera.trace` and `pointer.entity` aren't built against it"
        ),
        "{said:#?}"
    );
    let reads = "component Hook {\n    sync var at: Vec3? = none\n}\n\nclient component Look {\n    needs hook: Hook\n    on frame {\n        draw.line(from: camera.position, to: pointer.origin)\n    }\n}\n";
    linked(build(&backend, &[("look.pta", reads)]));
}
