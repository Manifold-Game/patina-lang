//! Tier 1: `pointer` in client code, from the engine's `manifold:pointer_view` (the
//! mouse: whether the cursor is free and over the game's view, the ray through it and
//! the block under that ray). As for `camera` (`reach_camera.rs`): the client systems
//! declare the resource and the mod claims its payload; client code reads each member
//! as the engine writes it, and `on_ground` is worked out from the ray; before there
//! is a pointer the run ends; server code is refused it (P0859). And a mod that reads
//! no pointer still builds against an engine that publishes none. The pointer's bytes
//! here are encoded from the engine's own description of `PointerView`, never from a
//! layout written in this file. Fails without an engine.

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
const DRAW: &str = "manifold:render/world-overlay#draw-frame";
const SOUND: &str = "manifold:render/local-cues#play-sound";

/// What the engine says of the pointer in a tick: the fields client code reads.
#[derive(Clone, Copy, Debug)]
struct Pointer {
    free: bool,
    over: bool,
    origin: [f32; 3],
    dir: [f32; 3],
    /// The block under the ray and the face the ray met.
    hit: Option<([i32; 3], [i8; 3])>,
}

/// A free cursor over the view, looking down and south at a block's top face.
const DOWN: Pointer = Pointer {
    free: true,
    over: true,
    origin: [10.5, 80.0, -3.25],
    dir: [0.0, -0.8, 0.6],
    hit: Some(([-3, 70, 1_000_000], [0, 1, 0])),
};

/// `manifold:pointer_view` as the engine's `PointerView`, encoded by the engine's
/// description of it. What client code doesn't read (the buttons, the wheel, the
/// modifiers, the cursor's pixels, the block's value) is given values that aren't
/// zero, so a read at a wrong offset shows.
fn view(backend: &Backend, p: &Pointer) -> Vec<u8> {
    let f32s = |a: &[f32]| Value::list(a.iter().map(|x| Value::F32(*x)));
    let hit = match p.hit {
        Some((pos, normal)) => Value::some(Value::record([
            (
                "pos",
                Value::list(pos.iter().map(|n| Value::Int(i64::from(*n)))),
            ),
            (
                "normal",
                Value::list(normal.iter().map(|n| Value::Int(i64::from(*n)))),
            ),
            ("value", Value::Uint(300)),
        ])),
        None => Value::none(),
    };
    patina_host::value::encode_payload(
        &backend.bundle.schemas,
        "pointer-view",
        &Value::record([
            ("buttons_held", Value::Uint(5)),
            ("buttons_pressed", Value::Uint(1)),
            ("buttons_released", Value::Uint(4)),
            ("wheel", f32s(&[0.5, -1.0])),
            ("modifiers", Value::Uint(3)),
            ("cursor_px", f32s(&[640.5, 360.25])),
            ("cursor_free", Value::Bool(p.free)),
            ("over_viewport", Value::Bool(p.over)),
            ("ray_origin", f32s(&p.origin)),
            ("ray_dir", f32s(&p.dir)),
            ("hit", hit),
        ]),
    )
    .expect("the engine's `pointer-view` encodes")
}

/// A resource as a client has it now: its bytes, or none yet.
type Shown = Rc<RefCell<Option<Vec<u8>>>>;

fn shown(bytes: Option<Vec<u8>>) -> Shown {
    Rc::new(RefCell::new(bytes))
}

/// A client's host with entity 4 in view: each resource of `resources` as it is
/// shown now (a read of any other fails the test), and the frames drawn.
fn client(h: &mut Scripted, resources: Vec<(u64, Shown)>) -> Rc<RefCell<Vec<Vec<u8>>>> {
    h.on(READ, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let id = args[1].i64() as u64;
        let (_, now) = resources
            .iter()
            .find(|(r, _)| *r == id)
            .unwrap_or_else(|| panic!("read resource {id}"));
        match &*now.borrow() {
            Some(bytes) => cx.list_at(rp, 1, 4, bytes),
            None => cx.u8(rp, 0),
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
    let drawn: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let into = Rc::clone(&drawn);
    h.on(DRAW, move |cx, args| {
        into.borrow_mut().push(cx.bytes(args[0], args[1]));
        ok(cx, args)
    });
    drawn
}

/// The mod started on a player's machine.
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

fn systems_of<'v>(decls: &'v Value, side: &str) -> Vec<&'v Value> {
    items(at(decls, side))
        .iter()
        .flat_map(|m| items(at(m, "systems")).iter())
        .collect()
}

fn read_set(system: &Value) -> Vec<u64> {
    let mut ids: Vec<u64> = items(at(system, "read_set")).iter().map(uint).collect();
    ids.sort_unstable();
    ids
}

fn pointer_id(backend: &Backend) -> u64 {
    backend.bundle.description.resources["pointer_view"].type_id
}

fn idx(backend: &Backend, ty: &str, name: &str) -> u8 {
    backend.bundle.schemas.variant(ty, name).unwrap().index as u8
}

/// A line from `a` to `b` in the fixed style, as the engine's `FrameShape` reads it
/// (as `reach_camera.rs` builds one).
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

/// Where the ray of `p` crosses the level plane at `height`, as the compiled code
/// works it out: in `f64`s, the height as it was asked.
fn ground(p: &Pointer, height: f64) -> Option<[f64; 3]> {
    let o = p.origin.map(f64::from);
    let d = p.dir.map(f64::from);
    if d[1] == 0.0 {
        return None;
    }
    let along = (height - o[1]) / d[1];
    (along >= 0.0).then(|| [o[0] + along * d[0], height, o[2] + along * d[2]])
}

// ---- A frame reads every member -----------------------------------------------------

const POINT: &str = "component Hook {
    sync var at: Vec3? = none
}

client component Point {
    needs hook: Hook

    on frame {
        draw.line(from: pointer.origin, to: pointer.direction)
        if pointer.free && pointer.over_view {
            draw.line(from: pointer.direction, to: pointer.origin)
        }
        if let ground = pointer.on_ground(at: 64m) {
            draw.line(from: ground, to: ground)
        }
        if let face = pointer.face {
            draw.line(from: face, to: face)
        }
        if let block = pointer.block {
            if block.x == -3 && block.y == 70 && block.z == 1000000 {
                draw.line(from: pointer.origin, to: pointer.origin)
            }
        }
    }
}
";

#[test]
fn the_frame_reads_the_pointer_as_the_engine_writes_it() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("point.pta", POINT)]));
    let decls = declared(&backend, &linked);
    let id = pointer_id(&backend);
    let systems = systems_of(&decls, "client");
    assert_eq!(read_set(systems[0]), [id], "it reads the pointer");
    let claimed: Vec<&str> = items(at(&decls, "payloads"))
        .iter()
        .map(|c| text(at(c, "schema")))
        .collect();
    assert!(claimed.contains(&"pointer-view"), "{claimed:?}");
    // The bytes are the engine's: 46 of what is always there, then the block (its
    // byte, a place of one, two and three bytes, a face, a value of two).
    assert_eq!(view(&backend, &DOWN).len(), 58);

    // Looking up, off the view, at nothing: only the ray is drawn.
    let up = Pointer {
        over: false,
        dir: [0.6, 0.8, 0.0],
        hit: None,
        ..DOWN
    };
    // A block the frame's code doesn't name: its face is drawn, its mark is not.
    let other = Pointer {
        hit: Some(([-3, 71, 1_000_000], [-1, 0, 0])),
        ..DOWN
    };
    for (what, p) in [("down", DOWN), ("up", up), ("another block", other)] {
        let mut h = Scripted::new();
        fresh(&mut h, &decls, 4, true);
        let drawn = client(&mut h, vec![(id, shown(Some(view(&backend, &p))))]);
        let mut run = Run::new(&linked, h);
        start(&mut run);
        system(&mut run, 0);
        let o = p.origin.map(f64::from);
        let d = p.dir.map(f64::from);
        let mut shapes = vec![line(&backend, o, d)];
        if p.free && p.over {
            shapes.push(line(&backend, d, o));
        }
        if let Some(g) = ground(&p, 64.0) {
            shapes.push(line(&backend, g, g));
        }
        if let Some((pos, normal)) = p.hit {
            let n = normal.map(f64::from);
            shapes.push(line(&backend, n, n));
            if pos == [-3, 70, 1_000_000] {
                shapes.push(line(&backend, o, o));
            }
        }
        let mut want = vec![shapes.len() as u8];
        for sh in &shapes {
            want.extend(sh);
        }
        assert_eq!(*drawn.borrow(), [want], "{what}");
    }
    // The cases above differ in what they draw: five lines, one, four.
    assert_eq!(ground(&DOWN, 64.0).map(|g| g[1]), Some(64.0));
    assert_eq!(ground(&up, 64.0), None);
}

/// Client code asks whether there is a block or a face under the pointer with
/// `!= none` and `== none` (limits had them as P0903, written with `if let`): a
/// `BlockPos?` and a `Vec3?` asked only whether they are there.
const THERE: &str = "component Hook {
    sync var at: Vec3? = none
}

client component Point {
    needs hook: Hook

    on frame {
        if pointer.block != none {
            draw.line(from: pointer.origin, to: pointer.origin)
        }
        if pointer.block == none {
            draw.line(from: pointer.direction, to: pointer.direction)
        }
        if none == pointer.face {
            draw.line(from: pointer.direction, to: pointer.origin)
        }
    }
}
";

#[test]
fn client_code_compares_the_block_and_the_face_with_none() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("point.pta", THERE)]));
    let decls = declared(&backend, &linked);
    let id = pointer_id(&backend);
    let nothing = Pointer { hit: None, ..DOWN };
    for (what, p) in [("a block", DOWN), ("nothing", nothing)] {
        let mut h = Scripted::new();
        fresh(&mut h, &decls, 4, true);
        let drawn = client(&mut h, vec![(id, shown(Some(view(&backend, &p))))]);
        let mut run = Run::new(&linked, h);
        start(&mut run);
        system(&mut run, 0);
        let o = p.origin.map(f64::from);
        let d = p.dir.map(f64::from);
        let shapes = if p.hit.is_some() {
            vec![line(&backend, o, o)]
        } else {
            vec![line(&backend, d, d), line(&backend, d, o)]
        };
        let mut want = vec![shapes.len() as u8];
        for sh in &shapes {
            want.extend(sh);
        }
        assert_eq!(*drawn.borrow(), [want], "{what}");
    }
}

// ---- Each member's function, asked directly -------------------------------------------

/// The POINT mod started on a client whose pointer is `now`.
fn pointing<'m>(backend: &Backend, linked: &'m patina_manifold::Linked, now: &Shown) -> Run<'m> {
    let decls = declared(backend, linked);
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    client(&mut h, vec![(pointer_id(backend), Rc::clone(now))]);
    let mut run = Run::new(linked, h);
    start(&mut run);
    run
}

/// What the compiled code's function for `pointer.<member>` gives.
fn ask(run: &mut Run<'_>, member: &str, args: &[Val]) -> Vec<Val> {
    run.call(&format!("patina.client.pointer.{member}"), args)
        .unwrap_or_else(|e| panic!("pointer.{member}: {e:?}"))
}

fn some_f64(v: [f64; 3]) -> Vec<Val> {
    vec![Val::I32(1), Val::F64(v[0]), Val::F64(v[1]), Val::F64(v[2])]
}

fn no_f64() -> Vec<Val> {
    vec![Val::I32(0), Val::F64(0.0), Val::F64(0.0), Val::F64(0.0)]
}

#[test]
fn each_member_is_read_from_its_bytes() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("point.pta", POINT)]));
    let now = shown(None);
    let mut run = pointing(&backend, &linked, &now);
    let show = |p: &Pointer| *now.borrow_mut() = Some(view(&backend, p));

    // The two bits, each its own.
    for (free, over) in [(false, false), (true, false), (false, true), (true, true)] {
        show(&Pointer { free, over, ..DOWN });
        assert_eq!(ask(&mut run, "free", &[]), [Val::I32(i32::from(free))]);
        assert_eq!(ask(&mut run, "over_view", &[]), [Val::I32(i32::from(over))]);
    }

    // The ray: each `f32` as the `f64` of the same value.
    show(&DOWN);
    let f64s = |v: [f32; 3]| v.map(|x| Val::F64(f64::from(x)));
    assert_eq!(ask(&mut run, "origin", &[]), f64s(DOWN.origin));
    assert_eq!(ask(&mut run, "direction", &[]), f64s(DOWN.dir));
    assert_eq!(
        ask(&mut run, "direction", &[])[1],
        Val::F64(f64::from(-0.8f32))
    );

    // The block: places of one to five bytes each, of either sign; and the face
    // after them, wherever they end.
    for pos in [
        [-3, 70, 1_000_000],
        [0, 0, 0],
        [-64, 63, -65],
        [64, -1, 1],
        [i32::MIN, i32::MAX, -8_192],
    ] {
        for normal in [[0i8, 1, 0], [-1, 0, 0], [0, 0, -1], [1, 0, 0]] {
            show(&Pointer {
                hit: Some((pos, normal)),
                ..DOWN
            });
            assert_eq!(
                ask(&mut run, "block", &[]),
                [
                    Val::I32(1),
                    Val::I64(i64::from(pos[0])),
                    Val::I64(i64::from(pos[1])),
                    Val::I64(i64::from(pos[2])),
                ],
                "{pos:?}"
            );
            assert_eq!(
                ask(&mut run, "face", &[]),
                some_f64(normal.map(f64::from)),
                "{pos:?} {normal:?}"
            );
        }
    }

    // No block under the ray: neither.
    show(&Pointer { hit: None, ..DOWN });
    assert_eq!(
        ask(&mut run, "block", &[]),
        [Val::I32(0), Val::I64(0), Val::I64(0), Val::I64(0)]
    );
    assert_eq!(ask(&mut run, "face", &[]), no_f64());
}

#[test]
fn on_ground_is_where_the_ray_crosses_a_height() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("point.pta", POINT)]));
    let now = shown(None);
    let mut run = pointing(&backend, &linked, &now);
    let mut on_ground = |p: &Pointer, height: f64| {
        *now.borrow_mut() = Some(view(&backend, p));
        ask(&mut run, "on_ground", &[Val::F64(height)])
    };
    let from = |origin: [f32; 3], dir: [f32; 3]| Pointer {
        origin,
        dir,
        ..DOWN
    };

    // Down onto a plane below: a place, at the height asked.
    let hit = ground(&DOWN, 64.0).expect("it crosses");
    assert_eq!(hit[0], 10.5);
    assert_eq!(hit[1], 64.0);
    assert!((hit[2] - 8.75).abs() < 1e-5, "{hit:?}");
    assert_eq!(on_ground(&DOWN, 64.0), some_f64(hit));
    // Up onto a plane above, and a height below zero.
    let up = from([0.0, 10.0, 0.0], [0.6, 0.8, 0.0]);
    let above = ground(&up, 50.0).expect("it crosses");
    assert!((above[0] - 30.0).abs() < 1e-5, "{above:?}");
    assert_eq!(on_ground(&up, 50.0), some_f64(above));
    assert_eq!(
        on_ground(&DOWN, -16.5),
        some_f64(ground(&DOWN, -16.5).expect("it crosses"))
    );
    // From the plane itself: where the ray starts.
    assert_eq!(on_ground(&DOWN, 80.0), some_f64([10.5, 80.0, -3.25]));

    // A level ray never crosses it (nor one written with a zero below nothing).
    assert_eq!(
        on_ground(&from([0.0, 80.0, 0.0], [1.0, 0.0, 0.0]), 64.0),
        no_f64()
    );
    assert_eq!(
        on_ground(&from([0.0, 80.0, 0.0], [0.6, -0.0, 0.8]), 64.0),
        no_f64()
    );
    // Nor a level ray in the plane.
    assert_eq!(
        on_ground(&from([0.0, 64.0, 0.0], [1.0, 0.0, 0.0]), 64.0),
        no_f64()
    );
    // The plane is behind the ray: above one that points down, below one that
    // points up.
    assert_eq!(on_ground(&DOWN, 100.0), no_f64());
    assert_eq!(on_ground(&up, 9.0), no_f64());
    // No direction (before there is a camera).
    assert_eq!(
        on_ground(&from([0.0, 80.0, 0.0], [0.0, 0.0, 0.0]), 64.0),
        no_f64()
    );
}

// ---- Before there is a pointer --------------------------------------------------------

const MARK: &str = "component Hook {
    sync var at: Vec3? = none
}

client component Mark {
    needs hook: Hook

    on frame {
        draw.line(from: pointer.origin, to: pointer.origin)
        entity.play_cue(@base:door_creak, at: pointer.origin)
    }
}
";

#[test]
fn before_there_is_a_pointer_the_run_ends() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mark.pta", MARK)]));
    let decls = declared(&backend, &linked);
    let now = shown(None);
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    let drawn = client(&mut h, vec![(pointer_id(&backend), Rc::clone(&now))]);
    h.on(SOUND, |_, _| Ok(vec![Val::I64(1)]));
    let mut run = Run::new(&linked, h);
    start(&mut run);

    // None yet: the handler returns at its first read. Nothing is drawn, and the
    // sound after it is never asked for.
    system(&mut run, 0);
    assert!(run.host().asked(SOUND).is_empty(), "no sound");
    assert!(
        drawn.borrow().iter().all(|frame| frame == &[0]),
        "nothing drawn: {:?}",
        drawn.borrow()
    );
    let before = drawn.borrow().len();

    // The next frame has one: the line and the sound, at the ray's start.
    *now.borrow_mut() = Some(view(&backend, &DOWN));
    system(&mut run, 0);
    let o = DOWN.origin.map(f64::from);
    let mut want = vec![1u8];
    want.extend(line(&backend, o, o));
    assert_eq!(drawn.borrow()[before..], [want]);
    let sound = run.host().asked(SOUND);
    assert_eq!(sound.len(), 1);
    assert_eq!(sound[0].args[3], Val::F64(o[0]));
}

// ---- A click: a press handler reads the block under the pointer -----------------------

/// The test mod's actions: a Local button.
const ACTIONS: &str = r#"[
    (key: "game:click", kind: Button, scope: Local),
]"#;

fn input_assets() -> Assets {
    let mut a = assets();
    patina_manifold::assets::add_data_file(&mut a, "data/declarations/actions.ron", ACTIONS);
    a
}

const CLICK: &str = "component Hook {
    sync var n = 0
}

client component Click {
    needs hook: Hook
    var clicks = 0
    var x = 0
    var y = 0
    var z = 0

    on press(@game:click) {
        clicks += 1
        if let block = pointer.block {
            x = block.x
            y = block.y
            z = block.z
        }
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

/// The click's client vars on entity 4, as client code wrote them: `clicks`, `x`,
/// `y`, `z`.
fn clicks(run: &mut Run<'_>) -> Vec<i64> {
    let bytes = &run.host().parts[&(4, part("click--client"))];
    let mut at = 0;
    let mut ints = Vec::new();
    for _ in 0..4 {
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

#[test]
fn a_press_reads_the_block_under_the_pointer() {
    let Some(backend) = backend() else { return };
    let linked = linked(build_with(
        &backend,
        &[("click.pta", CLICK)],
        input_assets(),
    ));
    let decls = declared(&backend, &linked);
    let res = &backend.bundle.description.resources;
    let (me_id, catalog_id, states_id, id) = (
        res["local_player"].type_id,
        res["action_catalog"].type_id,
        res["action_states"].type_id,
        pointer_id(&backend),
    );
    // The press system reads whose body it is, the catalog, the tick's states, and
    // the pointer its handler reads.
    let systems = systems_of(&decls, "client");
    let names: Vec<&str> = systems.iter().map(|s| text(at(s, "name"))).collect();
    assert_eq!(names, ["patina_input"]);
    let mut want = vec![me_id, catalog_id, states_id, id];
    want.sort_unstable();
    assert_eq!(read_set(systems[0]), want);

    let tick = shown(Some(states(1, 0, 0)));
    let pointer = shown(Some(view(&backend, &DOWN)));
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    client(
        &mut h,
        vec![
            (me_id, shown(Some(local_player()))),
            (
                catalog_id,
                shown(Some(catalog(&["other:thing", "game:click"]))),
            ),
            (states_id, Rc::clone(&tick)),
            (id, Rc::clone(&pointer)),
        ],
    );
    let mut run = Run::new(&linked, h);
    start(&mut run);
    // Nothing pressed: the handler doesn't run.
    system(&mut run, 0);
    assert_eq!(clicks(&mut run), [0, 0, 0, 0]);
    // A click (handle 1) on a block: counted, and the block is the pointer's.
    *tick.borrow_mut() = Some(states(2, 0b10, 0b10));
    system(&mut run, 0);
    assert_eq!(clicks(&mut run), [1, -3, 70, 1_000_000]);
    // A click at nothing: counted, the block left as it was.
    *tick.borrow_mut() = Some(states(3, 0, 0));
    system(&mut run, 0);
    *pointer.borrow_mut() = Some(view(&backend, &Pointer { hit: None, ..DOWN }));
    *tick.borrow_mut() = Some(states(4, 0b10, 0b10));
    system(&mut run, 0);
    assert_eq!(clicks(&mut run), [2, -3, 70, 1_000_000]);
    // A click before there is a pointer: its run ends, and its vars are left as
    // they were, the count too.
    *tick.borrow_mut() = Some(states(5, 0, 0));
    system(&mut run, 0);
    *pointer.borrow_mut() = None;
    *tick.borrow_mut() = Some(states(6, 0b10, 0b10));
    system(&mut run, 0);
    assert_eq!(clicks(&mut run), [2, -3, 70, 1_000_000]);
}

// ---- A `sync` event's handler declares it too -----------------------------------------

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
    on hero.leveled_up(level: int) {
        seen = pointer.origin.y
    }
}
";

#[test]
fn a_sync_handler_declares_the_pointer() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("hero.pta", HERO)]));
    let decls = declared(&backend, &linked);
    let synced: Vec<_> = systems_of(&decls, "client")
        .into_iter()
        .filter(|s| text(at(s, "name")) == "patina_synced")
        .collect();
    assert_eq!(synced.len(), 1);
    assert_eq!(read_set(synced[0]), [pointer_id(&backend)]);
}

// ---- Server code has none ---------------------------------------------------------------

#[test]
fn server_code_has_no_pointer() {
    let Some(backend) = backend() else { return };
    for read in [
        "pointer.free",
        "pointer.over_view",
        "pointer.origin",
        "pointer.direction",
        "pointer.on_ground(at: 64m)",
        "pointer.block",
        "pointer.face",
    ] {
        let src = format!(
            "component Peek {{\n    var uses = 0\n    on use(other) {{\n        let seen = {read}\n        uses += 1\n    }}\n}}\n"
        );
        let b = build(&backend, &[("peek.pta", &src)]);
        let (code, msg) = first_error(&b);
        assert_eq!(code, "P0859", "{read}: {msg}");
        assert!(msg.contains("`pointer`"), "{read}: {msg}");
        let errors = b.diagnostics.iter().filter(|d| d.is_error()).count();
        assert_eq!(errors, 1, "{read}: {:?}", b.diagnostics);
    }
}

// ---- An engine that publishes no pointer ------------------------------------------------

/// The engine's host bundle as an engine from before the pointer was published
/// would have it: no `pointer_view` resource, payload or types.
fn before_the_pointer() -> Option<Arc<Backend>> {
    let mut bundle = HostBundle::read_manifold_checkout(&engine()?).expect("the host bundle");
    bundle
        .description
        .resources
        .remove("pointer_view")
        .expect("the engine publishes the pointer");
    bundle.schemas.payloads.remove("pointer-view");
    bundle.schemas.types.remove("PointerView");
    bundle.schemas.types.remove("PointerHit");
    Some(Arc::new(Backend::new(bundle).expect("the backend")))
}

const LOOK: &str = "component Hook {
    sync var at: Vec3? = none
}

client component Look {
    needs hook: Hook

    on frame {
        draw.line(from: camera.position, to: camera.forward)
    }
}
";

#[test]
fn an_engine_without_the_pointer_builds_what_reads_none() {
    let Some(old) = before_the_pointer() else {
        return;
    };
    // Client code that reads no pointer builds as it did.
    let look = linked(build(&old, &[("look.pta", LOOK)]));
    let Some(new) = backend() else { return };
    let same = linked(build(&new, &[("look.pta", LOOK)]));
    assert_eq!(look.core, same.core, "the same code against either engine");
    // What reads it is refused, saying what the engine lacks.
    let b = build(&old, &[("point.pta", POINT)]);
    let (code, msg) = first_error(&b);
    assert_eq!(code, "P0990", "{msg}");
    assert!(
        msg.contains("no pointer") && msg.contains("resources.pointer_view"),
        "{msg}"
    );
}

#[test]
fn a_pointer_of_another_shape_is_refused() {
    use patina_host::schema::TypeDef;
    let Some(engine) = engine() else { return };
    // The cursor's two bits the other way round: the names say so.
    let mut bundle = HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
    let Some(TypeDef::Struct(fields)) = bundle.schemas.types.get_mut("PointerView") else {
        panic!("`PointerView` is a record");
    };
    let free = fields
        .iter()
        .position(|f| f.name == "cursor_free")
        .expect("`cursor_free`");
    fields.swap(free, free + 1);
    let backend = Arc::new(Backend::new(bundle).expect("the backend"));
    let (code, msg) = first_error(&build(&backend, &[("point.pta", POINT)]));
    assert_eq!(code, "P0990", "{msg}");
    assert!(msg.contains("the pointer is"), "{msg}");

    // A block under it that starts with something else.
    let mut bundle = HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
    let Some(TypeDef::Struct(fields)) = bundle.schemas.types.get_mut("PointerHit") else {
        panic!("`PointerHit` is a record");
    };
    fields.swap(0, 2);
    let backend = Arc::new(Backend::new(bundle).expect("the backend"));
    let (code, msg) = first_error(&build(&backend, &[("point.pta", POINT)]));
    assert_eq!(code, "P0990", "{msg}");
    assert!(msg.contains("the block under the pointer"), "{msg}");
}

// ---- What it costs in a mod's bytes -------------------------------------------------

/// The shipped bytes (the component without its two names sections) of `src`.
fn shipped(backend: &Arc<Backend>, src: &str) -> i64 {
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

/// A frame that draws a line from the hook's place when `when` holds, to `to`.
fn look(when: &str, to: &str) -> String {
    format!(
        "component Hook {{\n    sync var at: Vec3? = none\n}}\n\nclient component Look {{\n    needs hook: Hook\n\n    on frame {{\n        if let p = hook.at {{\n            if {when} {{\n                draw.line(from: p, to: {to})\n            }}\n        }}\n    }}\n}}\n"
    )
}

/// The gates, each the measured bytes plus a tenth, rounded down, set in the commit
/// that measured them (against engine `fb62f68c6a`).
const GATES: &[(&str, i64)] = &[
    ("pointer.origin, first", 537),           // measured 489
    ("pointer.direction beside origin", 159), // measured 145
    ("pointer.free, first", 469),             // measured 427
    ("pointer.on_ground, first", 779),        // measured 709
    ("pointer.block, first", 812),            // measured 739
    ("pointer.face, first", 753),             // measured 685
];

#[test]
fn what_the_pointer_costs_in_bytes() {
    let Some(backend) = backend() else { return };
    let base = shipped(&backend, &look("true", "p"));
    let origin = shipped(&backend, &look("true", "pointer.origin"));
    let rows = [
        ("pointer.origin, first", origin - base),
        (
            "pointer.direction beside origin",
            shipped(
                &backend,
                &look("true", "pointer.origin + pointer.direction"),
            ) - origin,
        ),
        (
            "pointer.free, first",
            shipped(&backend, &look("pointer.free", "p")) - base,
        ),
        (
            "pointer.on_ground, first",
            shipped(&backend, &look("true", "pointer.on_ground(at: 64m) ?? p")) - base,
        ),
        (
            "pointer.block, first",
            shipped(&backend, &look("let block = pointer.block", "p")) - base,
        ),
        (
            "pointer.face, first",
            shipped(&backend, &look("true", "pointer.face ?? p")) - base,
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
