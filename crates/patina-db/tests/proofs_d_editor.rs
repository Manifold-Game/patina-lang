//! Editor code (proofs-d): a stroke's `world.surface_at` outside the stroke's
//! columns, and a gizmo's `snap: 0`, run in the interpreter as the editor's kernel
//! instance would call them (`brush_wire`). Fails without an engine.

mod brush_wire;
mod review_backend_support;

use brush_wire::*;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// Grass (value 3, type 1) and water (value 7, type 2, `base:liquid`).
const GRASS: u32 = 3;
const WATER: u32 = 7;

/// A stroke over 6 × 6 columns of flat grass from (0, 0), topped at y = 10, with
/// three blueprints and a density of 1.
fn meadow(seed: u64) -> Req {
    let mut columns = Vec::new();
    let mut targets = Vec::new();
    for x in 0..6 {
        for z in 0..6 {
            columns.push((x, z, Some((10, GRASS, Some(0)))));
            targets.push(([x, 10, z], targets.len() as u64));
        }
    }
    Req {
        major: 1,
        min: [0, 9, 0],
        size: [6, 3, 6],
        values: vec![GRASS; 6 * 3 * 6],
        missing: Vec::new(),
        targets,
        options: Vec::new(),
        seed,
        resume: None,
        exts: vec![
            (2, named_values(&[])),
            (3, value_types(&[(GRASS, 1), (WATER, 2)])),
            (5, trait_sets(&[])),
            (6, area(&columns)),
        ],
    }
    .option("trees", Opt::Blueprints(vec![0, 1, 2]))
    .option("density", Opt::Float(1.0))
}

fn placed(run: &mut Run<'_>, req: &Req) -> Vec<Placed> {
    match invoke(run, "enki:brush", "game:edge", &req.bytes()) {
        Answer::Reply(reply) => match read_stroke(&reply) {
            Stroke::Done { writes, placed } => {
                assert!(writes.is_empty(), "{writes:?}");
                placed
            }
            other => panic!("{other:?}"),
        },
        other => panic!("a reply wanted: {other:?}"),
    }
}

/// A brush that places a tree only where the ground a hundred metres east is
/// `asked` (`== none`, `!= none`).
fn edge(asked: &str) -> String {
    format!(
        "brush Edge {{
    let trees: [Blueprint] = [@game:oak_small, @game:oak_tall, @game:birch]
    let density: 0.0..0.2 = 0.02

    on stroke(area: BrushArea) {{
        let east: Vec3 = .east
        for spot in area.scatter(density: density, spacing: 1m) {{
            let ground = world.surface_at(spot) ?? continue
            if world.surface_at(spot + east * 100.0) {asked} {{
                edit.place(random(from: trees), at: ground.position, turns: 0)
            }}
        }}
    }}
}}
"
    )
}

/// `world.surface_at` answers in the stroke's columns and gives none outside them
/// [E2]: a hundred metres east of every spot is none, and the ground under it is
/// not.
#[test]
fn the_ground_outside_a_strokes_columns_is_none() {
    let Some(backend) = backend() else { return };
    let outside_none = linked(build(&backend, &[("edge.pta", &edge("== none"))]));
    let mut run = Run::new(&outside_none, Scripted::new());
    let trees = placed(&mut run, &meadow(7));
    assert!(!trees.is_empty(), "every spot's east is outside: none");
    assert!(run.host().log.is_empty(), "{:?}", run.host().log);
    let outside_some = linked(build(&backend, &[("edge.pta", &edge("!= none"))]));
    let mut run = Run::new(&outside_some, Scripted::new());
    assert_eq!(placed(&mut run, &meadow(7)), vec![], "never ground outside");
}

/// The hinge's settings as the engine encodes them: `pivot`, `axis` (yaw),
/// `open_angle` (radians), `duration`, `easing` and `sound`.
fn settings(open_angle: f64) -> Vec<u8> {
    W::default()
        .str("hinge")
        .uint(0)
        .raw(&open_angle.to_le_bytes())
        .raw(&0.4f64.to_le_bytes())
        .uint(2)
        .uint(0)
        .0
}

/// A draw request of one unselected hinge at the origin, not dragged.
fn one_row() -> Vec<u8> {
    let settings = settings(1.0);
    let mut w = W::default()
        .uint(1)
        .uint(0)
        .uint(1)
        .uint(7)
        .uint(settings.len() as u64)
        .raw(&settings)
        .uint(1)
        .str("hinge");
    for v in [0.0f64; 3] {
        w = w.raw(&v.to_le_bytes());
    }
    w.byte(0).byte(0).uint(0).0
}

/// `snap: 0` snaps to the setting's step, or not at all when it has none: the
/// kernel ties the arc to `open_angle` with a snap of 0, and the description gives
/// the setting's step, which the editor snaps to (none for `open_angle`). With
/// `snap: 15deg` the kernel gives that.
#[test]
fn snap_0_leaves_the_step_to_the_setting() {
    let Some(backend) = backend() else { return };
    let hinge = read("examples/scripts/01-door/hinge.pta");
    let gizmo = read("examples/scripts/10-scatter-brush/hinge_gizmo.pta");
    let snapped = |snap: &str| {
        let src = gizmo.replace("snap: 15deg", &format!("snap: {snap}"));
        let l = linked(build(
            &backend,
            &[("hinge.pta", &hinge), ("hinge_gizmo.pta", &src)],
        ));
        let mut run = Run::new(&l, Scripted::new());
        let described = describe(&mut run, b"enki:gizmo");
        let reply = match invoke(&mut run, "enki:gizmo", "game:hinge", &one_row()) {
            Answer::Reply(r) => r,
            other => panic!("a reply wanted: {other:?}"),
        };
        (described, reply)
    };
    // The arc's tie is the reply's end: tied, field 2, the snap, then no extension.
    let tie = |snap: f64| {
        let mut t = vec![1u8, 2];
        t.extend(snap.to_le_bytes());
        t.push(0);
        t
    };
    let (described, reply) = snapped("0");
    assert!(reply.ends_with(&tie(0.0)), "{reply:?}");
    // The description: `open_angle`, an angle with no range and no step.
    let field = W::default()
        .uint(2)
        .str("open_angle")
        .uint(0)
        .byte(0)
        .byte(0)
        .uint(0)
        .0;
    assert!(described.ends_with(&field), "{described:?}");
    let (described_15, reply) = snapped("15deg");
    assert!(reply.ends_with(&tie(15f64.to_radians())), "{reply:?}");
    assert_eq!(
        described, described_15,
        "the snap is the drag's, not the setting's"
    );
}
