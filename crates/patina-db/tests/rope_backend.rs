//! Rung 14, stage 3: client code compiled (`specs/rung-14.md` 1.1 to 1.5). The
//! grapple's folder builds with its rope; the declarations' client side holds one
//! `ClientFrame` system; the linked module, started on a client and run in the
//! interpreter against a scripted host, draws what the engine's `draw-frame` takes.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_wasm::abi::Types;
use review_backend_support::*;

fn grapple_files() -> Vec<(&'static str, String)> {
    vec![
        (
            "grapple.pta",
            read("examples/scripts/08-grapple/grapple.pta"),
        ),
        (
            "grapple_rope.pta",
            read("examples/scripts/08-grapple/grapple_rope.pta"),
        ),
        (
            "pull.pta",
            read("tests/mods/patina-grapple/scripts/pull.pta"),
        ),
        (
            "cooldown.pta",
            read("tests/mods/patina-grapple/scripts/cooldown.pta"),
        ),
    ]
}

fn built(
    backend: &std::sync::Arc<patina_manifold::Backend>,
    files: &[(&str, String)],
) -> patina_manifold::Linked {
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
    linked(build(backend, &files))
}

fn systems_of<'v>(decls: &'v patina_host::Value, side: &str) -> Vec<&'v patina_host::Value> {
    items(at(decls, side))
        .iter()
        .flat_map(|m| items(at(m, "systems")).iter())
        .collect()
}

fn replication(decls: &patina_host::Value, local: &str) -> String {
    for manifest in items(at(decls, "server")) {
        for c in items(at(manifest, "components")) {
            if text(at(c, "local_id")) == local {
                return format!("{:?}", at(c, "replication"));
            }
        }
    }
    panic!("no part `{local}`")
}

#[test]
fn the_rope_builds_with_one_client_frame_system() {
    let Some(backend) = backend() else { return };
    let linked = built(&backend, &grapple_files());
    let decls = declared(&backend, &linked);
    let client = systems_of(&decls, "client");
    assert_eq!(client.len(), 1, "one frame system: {client:?}");
    assert_eq!(text(at(client[0], "name")), "patina_frame");
    assert_eq!(
        format!("{:?}", at(client[0], "schedule")),
        "Variant(\"ClientFrame\", None)"
    );
    let reads: Vec<u64> = items(at(client[0], "read_components"))
        .iter()
        .map(uint)
        .collect();
    for local in ["grapple_rope", "grapple_rope--settings", "grapple--public"] {
        assert!(
            reads.contains(&part(local)),
            "it reads `{local}`: {reads:?}"
        );
    }
    assert!(items(at(client[0], "write_components")).is_empty());
    assert!(
        items(at(client[0], "read_set")).is_empty(),
        "no `dt`, no frame clock"
    );
    assert!(
        systems_of(&decls, "server")
            .iter()
            .all(|s| text(at(s, "name")) != "patina_frame"),
        "the server runs no client code"
    );
    // Only the shape it draws has an encoder.
    // The rope's encoder, its first end a socket and its second a place.
    assert!(linked.pir.function("patina.draw.rope.sa:hand_r").is_some());
    for unused in [
        "patina.draw.rope.aa",
        "patina.draw.line.aa",
        "patina.draw.ring.a",
    ] {
        assert!(linked.pir.function(unused).is_none(), "`{unused}`");
    }
    // The rope is on every machine that sees the body: its part and its settings.
    for local in ["grapple_rope", "grapple_rope--settings"] {
        assert!(
            replication(&decls, local).contains("Replicated"),
            "`{local}`"
        );
    }
}

/// What a client's frame asks of the engine, answered: the entities carrying the
/// rope's part, `hand_r` of the drawn pose, and `draw-frame`, whose bytes are kept.
struct Client {
    drawn: Rc<RefCell<Vec<Vec<u8>>>>,
    logged: Rc<RefCell<usize>>,
}

const HAND: [f64; 3] = [1.0, 17.5, 0.25];

fn client(h: &mut Scripted, backend: &patina_manifold::Backend, carriers: Vec<u64>) -> Client {
    let t = Types::new(&backend.resolve);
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
    let logged: Rc<RefCell<usize>> = Rc::default();
    let n = Rc::clone(&logged);
    h.on("manifold:core/diagnostics#report", move |_, _| {
        *n.borrow_mut() += 1;
        Ok(vec![])
    });
    Client { drawn, logged }
}

/// The engine's start of the client instance, then one frame: `run-system` of the
/// client's system 0.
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

/// Postcard of one shape as the engine's `FrameShape` reads it.
struct Shape(Vec<u8>);

impl Shape {
    fn new(backend: &patina_manifold::Backend, kind: &str) -> Shape {
        Shape(vec![idx(backend, "FrameShape", kind)])
    }
    fn at(mut self, backend: &patina_manifold::Backend, p: [f64; 3]) -> Shape {
        self.0.push(idx(backend, "FramePoint", "At"));
        for x in p {
            self.0.extend(x.to_le_bytes());
        }
        self
    }
    /// `FramePoint::Socket`: the entity (LEB128), the socket's name, no offset.
    fn socket(mut self, backend: &patina_manifold::Backend, entity: u64, name: &str) -> Shape {
        self.0.push(idx(backend, "FramePoint", "Socket"));
        varint(entity, &mut self.0);
        varint(name.len() as u64, &mut self.0);
        self.0.extend(name.as_bytes());
        self.0.extend([0u8; 12]);
        self
    }
    fn f32(mut self, x: f32) -> Shape {
        self.0.extend(x.to_le_bytes());
        self
    }
    fn byte(mut self, b: u8) -> Shape {
        self.0.push(b);
        self
    }
    /// The fixed style: sRGB `#c89b5a`, no fill, 2 px, tested against depth.
    fn style(mut self, backend: &patina_manifold::Backend) -> Vec<u8> {
        self.0.push(idx(backend, "Color", "Srgba8"));
        self.0.extend([0xc8, 0x9b, 0x5a, 0xff, 0]);
        self.0.extend(2.0f32.to_le_bytes());
        self.0.push(idx(backend, "DepthMode", "Occluded"));
        self.0
    }
}

fn idx(backend: &patina_manifold::Backend, ty: &str, name: &str) -> u8 {
    backend.bundle.schemas.variant(ty, name).unwrap().index as u8
}

fn frame_of(shapes: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![shapes.len() as u8];
    for s in shapes {
        out.extend(s);
    }
    out
}

fn anchored(at: [f64; 3]) -> Vec<u8> {
    let mut b = vec![1];
    for x in at {
        b.extend(x.to_le_bytes());
    }
    b
}

#[test]
fn a_frame_draws_the_rope_from_the_hand_to_the_anchor() {
    let Some(backend) = backend() else { return };
    let linked = built(&backend, &grapple_files());
    let decls = declared(&backend, &linked);
    const BODY: u64 = 4;
    let mut h = Scripted::new();
    fresh(&mut h, &decls, BODY, true);
    h.parts
        .insert((BODY, part("grapple--public")), anchored([4.0, 3.0, 6.0]));
    let c = client(&mut h, &backend, vec![BODY]);
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    let rope = Shape::new(&backend, "Rope")
        .socket(&backend, BODY, "hand_r")
        .at(&backend, [4.0, 3.0, 6.0])
        .f32(0.15)
        .byte(16)
        .style(&backend);
    assert_eq!(*c.drawn.borrow(), [frame_of(&[rope])]);
    assert!(
        run.m
            .host
            .asked("manifold:entity/model-pose#frame-of")
            .is_empty(),
        "the hand is the engine's to find when it draws"
    );
    assert!(
        run.m.host.asked("manifold:entity/entity#ref-of").is_empty(),
        "client code asks nothing of the server's"
    );
}

#[test]
fn no_anchor_draws_nothing_and_asks_nothing() {
    let Some(backend) = backend() else { return };
    let linked = built(&backend, &grapple_files());
    let decls = declared(&backend, &linked);
    const BODY: u64 = 4;
    let mut h = Scripted::new();
    fresh(&mut h, &decls, BODY, true);
    let c = client(&mut h, &backend, vec![BODY]);
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    assert!(c.drawn.borrow().is_empty(), "no shape, no call");
    assert!(
        run.m
            .host
            .asked("manifold:entity/model-pose#frame-of")
            .is_empty()
    );
}

const FAULTY: &str = "component Hook {
    sync var at: Vec3? = none
    sync var d = 1
}

client component Look {
    needs hook: Hook

    on frame(dt: time) {
        if let p = hook.at {
            let s = 6 % hook.d
            draw.ring(at: p, normal: p, radius: 60m/s * dt)
        }
    }
}
";

/// Two bodies: one's `on frame` faults (`%` by zero), the other's draws. The
/// fault says its reason in this machine's log and drops only its own shapes; `dt`
/// comes from the frame clock.
#[test]
fn a_fault_in_one_entity_drops_its_shapes_only() {
    let Some(backend) = backend() else { return };
    let linked = built(&backend, &[("look.pta", FAULTY.to_string())]);
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    for (e, d) in [(4u64, 0i64), (5, 2)] {
        fresh(&mut h, &decls, e, true);
        let mut public = anchored([1.0, 2.0, 3.0]);
        varint(zigzag(d), &mut public);
        h.parts.insert((e, part("hook--public")), public);
    }
    h.on(
        "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-resource",
        |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let mut clock = (1.0f32 / 60.0).to_le_bytes().to_vec();
            clock.extend(0f64.to_le_bytes());
            clock.push(9);
            cx.list_at(rp, 1, 4, &clock);
            Ok(vec![])
        },
    );
    let c = client(&mut h, &backend, vec![4, 5]);
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    let ring = Shape::new(&backend, "Ring")
        .at(&backend, [1.0, 2.0, 3.0])
        .f32(1.0)
        .f32(2.0)
        .f32(3.0)
        .f32((60.0 * f64::from(1.0f32 / 60.0)) as f32)
        .byte(32)
        .style(&backend);
    assert_eq!(
        *c.drawn.borrow(),
        [frame_of(&[ring])],
        "the second body's ring"
    );
    // The first body's problem, reported with its line; the run went on (E8).
    assert_eq!(*c.logged.borrow(), 1, "the first body's fault, reported");
    let reported = run.m.host.asked("manifold:core/diagnostics#report");
    assert_eq!(reported.len(), 1);
}

/// A socket used as a value (not a `draw.` call's end) is asked of the pose drawn
/// this frame (`model-pose.frame-of`), and the line starts there.
#[test]
fn a_socket_as_a_value_is_asked_of_the_drawn_pose() {
    let Some(backend) = backend() else { return };
    const HELD: &str = "component Hook {
    sync var at: Vec3? = none
}

client component Look {
    needs hook: Hook

    on frame {
        if let p = hook.at {
            let hand = entity.socket(@base:hand_r)
            draw.line(from: hand, to: p)
        }
    }
}
";
    let linked = built(&backend, &[("look.pta", HELD.to_string())]);
    let decls = declared(&backend, &linked);
    const BODY: u64 = 4;
    let mut h = Scripted::new();
    fresh(&mut h, &decls, BODY, true);
    h.parts
        .insert((BODY, part("hook--public")), anchored([4.0, 3.0, 6.0]));
    let c = client(&mut h, &backend, vec![BODY]);
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    let line = Shape::new(&backend, "Line")
        .at(&backend, HAND)
        .at(&backend, [4.0, 3.0, 6.0])
        .style(&backend);
    assert_eq!(*c.drawn.borrow(), [frame_of(&[line])]);
    assert_eq!(
        run.m
            .host
            .asked("manifold:entity/model-pose#frame-of")
            .len(),
        1,
        "the socket, found at once"
    );
}

const MINE: &str = "component Hook {
    sync var at: Vec3? = none
}

client component Look {
    needs hook: Hook

    on frame {
        if entity == me {
            if let p = hook.at {
                draw.line(from: p, to: p)
            }
        }
    }
}
";

/// `manifold:local_player` as `LocalPlayerView`: the body, the lasting id, the
/// connection.
fn local_player(body: u64) -> Vec<u8> {
    let mut b = Vec::new();
    varint(body, &mut b);
    b.extend(0x0123_4567_89ab_cdefu64.to_be_bytes());
    b.extend(0xfedc_ba98_7654_3210u64.to_be_bytes());
    varint(7, &mut b);
    b
}

/// `me` is this machine's body: of two anchored bodies, only that one draws; with no
/// local player yet, none does, and nothing traps.
#[test]
fn me_is_the_body_at_this_machine() {
    let Some(backend) = backend() else { return };
    let linked = built(&backend, &[("look.pta", MINE.to_string())]);
    let decls = declared(&backend, &linked);
    let client_sys = systems_of(&decls, "client");
    assert_eq!(
        items(at(client_sys[0], "read_set")).len(),
        1,
        "it reads the local player"
    );
    for spawned in [true, false] {
        let mut h = Scripted::new();
        for (e, at_) in [(4u64, [1.0, 2.0, 3.0]), (5, [4.0, 5.0, 6.0])] {
            fresh(&mut h, &decls, e, true);
            h.parts.insert((e, part("hook--public")), anchored(at_));
        }
        h.on(
            "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-resource",
            move |cx, args| {
                let rp = args[args.len() - 1].i32() as u32;
                if spawned {
                    cx.list_at(rp, 1, 4, &local_player(5));
                } else {
                    cx.u8(rp, 0);
                }
                Ok(vec![])
            },
        );
        let c = client(&mut h, &backend, vec![4, 5]);
        let mut run = Run::new(&linked, h);
        frame(&mut run);
        if spawned {
            let line = Shape::new(&backend, "Line")
                .at(&backend, [4.0, 5.0, 6.0])
                .at(&backend, [4.0, 5.0, 6.0])
                .style(&backend);
            assert_eq!(
                *c.drawn.borrow(),
                [frame_of(&[line])],
                "this machine's body"
            );
        } else {
            assert!(
                c.drawn.borrow().is_empty(),
                "no player here yet: nothing drawn"
            );
        }
    }
}

const COUNTS: &str = "component Hook {
    sync var at: Vec3? = none
}

client component Look {
    needs hook: Hook
    var frames = 0

    on frame {
        frames += 1
        if frames > 1 {
            if let p = hook.at {
                draw.line(from: p, to: p)
            }
        }
    }
}
";

/// A client var is each body's own on this machine: written back to the body's
/// client-only part (E5) when the run changes it, read again the next frame.
#[test]
fn a_client_var_is_kept_on_each_body() {
    let Some(backend) = backend() else { return };
    let linked = built(&backend, &[("look.pta", COUNTS.to_string())]);
    let decls = declared(&backend, &linked);
    assert!(replication(&decls, "look--client").contains("ClientOnly"));
    let client_sys = systems_of(&decls, "client");
    let writes: Vec<u64> = items(at(client_sys[0], "write_components"))
        .iter()
        .map(uint)
        .collect();
    assert_eq!(writes, [part("look--client")], "it writes its vars only");
    let mut h = Scripted::new();
    for e in [4u64, 5] {
        fresh(&mut h, &decls, e, true);
        h.parts
            .insert((e, part("hook--public")), anchored([1.0, 2.0, 3.0]));
    }
    let c = client(&mut h, &backend, vec![4, 5]);
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    assert!(
        c.drawn.borrow().is_empty(),
        "the first frame counts 1 on each"
    );
    for e in [4u64, 5] {
        let w = run.m.host.written(e, part("look--client"));
        assert_eq!(w.len(), 1, "body {e}'s count, written");
        let bytes = w[0].bytes.clone();
        run.m.host.parts.insert((e, part("look--client")), bytes);
    }
    frame(&mut run);
    assert_eq!(c.drawn.borrow().len(), 1, "the second frame draws");
    let shapes = c.drawn.borrow()[0].clone();
    assert_eq!(shapes[0], 2, "one line for each body");
}
