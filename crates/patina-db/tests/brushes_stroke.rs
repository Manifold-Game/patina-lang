//! An `on stroke` brush compiled (rung 16, stage 7): an extender of the editor's
//! `enki:brush` that targets the stroke's area, run here in the interpreter as the
//! editor's kernel instance would call it. The messages are Enki's brush API 1.1, its
//! group 2 tags as `enki-brush-api`'s `wire.rs` pins them
//! (`traits_area_targeting_and_blueprint_options_bytes_are_pinned`,
//! `trait_sets_and_area_bytes_are_pinned`, `placements_bytes_are_pinned`). Fails
//! without an engine.

mod brush_wire;
mod review_backend_support;

use brush_wire::*;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

fn scatter_trees() -> Option<patina_manifold::Linked> {
    let backend = backend()?;
    let src = review_backend_support::read("examples/scripts/10-scatter-brush/scatter_trees.pta");
    Some(linked(build(&backend, &[("scatter_trees.pta", &src)])))
}

fn one(name: &str, src: &str) -> Option<patina_manifold::Linked> {
    let backend = backend()?;
    Some(linked(build(&backend, &[(name, src)])))
}

/// Grass (value 3, type 1) and water (value 7, type 2, `base:liquid`).
const GRASS: u32 = 3;
const WATER: u32 = 7;

/// A stroke over 6 × 6 columns from (0, 0), each topped at y = 10 by `top(x, z)`, the
/// stroke's targets the tops, its snapshot the three layers around them. Its options:
/// three blueprints and `density`.
fn meadow(seed: u64, density: f64, top: impl Fn(i32, i32) -> (u32, Option<u8>)) -> Req {
    let mut columns = Vec::new();
    let mut targets = Vec::new();
    for x in 0..6 {
        for z in 0..6 {
            let (block, slope) = top(x, z);
            columns.push((x, z, Some((10, block, slope))));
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
            (5, trait_sets(&[&[WATER]])),
            (6, area(&columns)),
        ],
    }
    .option("trees", Opt::Blueprints(vec![0, 1, 2]))
    .option("density", Opt::Float(density))
}

fn stroke(run: &mut Run<'_>, entry: &str, req: &Req) -> Stroke {
    match invoke(run, "enki:brush", entry, &req.bytes()) {
        Answer::Reply(reply) => read_stroke(&reply),
        other => panic!("a reply wanted: {other:?}"),
    }
}

fn placed(s: Stroke) -> Vec<Placed> {
    match s {
        Stroke::Done { writes, placed } => {
            assert!(writes.is_empty(), "{writes:?}");
            placed
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn scatter_trees_describes_an_area_brush_that_asks_a_trait() {
    let Some(linked) = scatter_trees() else {
        return;
    };
    let mut run = Run::new(&linked, Scripted::new());
    let got = describe(&mut run, b"enki:brush");
    let named = W::default()
        .uint(1)
        .str("game:scatter_trees")
        .uint(0) // its code names no block
        .0;
    let traits = W::default()
        .uint(1)
        .str("game:scatter_trees")
        .uint(1)
        .str("base:liquid")
        .0;
    // `density`'s tooltip, the comment at the end of its line: no step, no unit.
    let info = W::default()
        .uint(1)
        .str("game:scatter_trees")
        .uint(1)
        .str("density")
        .byte(0) // step: none
        .byte(0) // unit: none
        .byte(1)
        .plain("trees per square metre: a slider")
        .0;
    let want = W::default()
        .uint(1)
        .uint(1) // version 1.1
        .uint(1) // one brush
        .str("game:scatter_trees")
        .plain("ScatterTrees")
        .uint(2) // two options: `spacing` and `max_slope` are constants
        .str("trees")
        .plain("trees")
        .uint(6) // OptionKind::Blueprints
        .uint(3)
        .str("game:oak_small")
        .str("game:oak_tall")
        .str("game:birch")
        .str("density")
        .plain("density")
        .uint(1) // OptionKind::Float { 0.02, 0.0, 0.2 }
        .raw(&0.02f64.to_le_bytes())
        .raw(&0.0f64.to_le_bytes())
        .raw(&0.2f64.to_le_bytes())
        .uint(2) // Targeting::Area
        .byte(0)
        .byte(0)
        .byte(1) // needs_seed: it scatters and draws
        .uint(3) // three extensions
        .ext(1, &named) // NAMED_BLOCKS
        .ext(4, &traits) // TRAITS
        .ext(8, &info) // OPTION_INFO
        .0;
    assert_eq!(got, want);
}

#[test]
fn scatter_trees_places_trees_on_flat_dry_ground_spaced_apart() {
    let Some(linked) = scatter_trees() else {
        return;
    };
    // Water at (1, 1); too steep at (4, 4); every other column grass at 10°.
    let ground = |x, z| match (x, z) {
        (1, 1) => (WATER, Some(0)),
        (4, 4) => (GRASS, Some(45)),
        _ => (GRASS, Some(10)),
    };
    let mut run = Run::new(&linked, Scripted::new());
    let trees = placed(stroke(
        &mut run,
        "game:scatter_trees",
        &meadow(7, 1.0, ground),
    ));
    assert!(!trees.is_empty());
    for (k, (number, at, turns, index)) in trees.iter().enumerate() {
        assert!(*number < 3, "{trees:?}");
        assert!(*turns < 4, "{trees:?}");
        assert_eq!(*index, k as u64, "emission order");
        assert_eq!(at[1], 10, "on the ground's top block");
        assert!((0..6).contains(&at[0]) && (0..6).contains(&at[2]));
        assert!(![[1, 10, 1], [4, 10, 4]].contains(at), "{trees:?}");
    }
    // Four metres apart: the points' columns are at least 4 − √2 apart.
    for (i, a) in trees.iter().enumerate() {
        for b in &trees[i + 1..] {
            let (dx, dz) = (a.1[0] - b.1[0], a.1[2] - b.1[2]);
            assert!(dx * dx + dz * dz >= 7, "{a:?} {b:?}");
        }
    }
    // It reads nothing of the host.
    assert!(run.host().log.is_empty(), "{:?}", run.host().log);
    // The preview is the result: the same stroke places the same; another seed
    // places otherwise.
    let mut again = Run::new(&linked, Scripted::new());
    let same = placed(stroke(
        &mut again,
        "game:scatter_trees",
        &meadow(7, 1.0, ground),
    ));
    assert_eq!(same, trees);
    let other = placed(stroke(
        &mut again,
        "game:scatter_trees",
        &meadow(8, 1.0, ground),
    ));
    assert_ne!(other, trees);
}

#[test]
fn scatter_trees_skips_water_and_steep_ground() {
    let Some(linked) = scatter_trees() else {
        return;
    };
    let mut run = Run::new(&linked, Scripted::new());
    let lake = placed(stroke(
        &mut run,
        "game:scatter_trees",
        &meadow(7, 1.0, |_, _| (WATER, Some(0))),
    ));
    assert_eq!(lake, vec![]);
    let cliff = placed(stroke(
        &mut run,
        "game:scatter_trees",
        &meadow(7, 1.0, |_, _| (GRASS, Some(31))),
    ));
    assert_eq!(cliff, vec![]);
    // No solid ground under the top: no surface.
    let bog = placed(stroke(
        &mut run,
        "game:scatter_trees",
        &meadow(7, 1.0, |_, _| (GRASS, None)),
    ));
    assert_eq!(bog, vec![]);
    // A density of none draws none.
    let none = placed(stroke(
        &mut run,
        "game:scatter_trees",
        &meadow(7, 0.0, |_, _| (GRASS, Some(0))),
    ));
    assert_eq!(none, vec![]);
}

#[test]
fn a_stroke_that_fails_says_its_line() {
    let Some(linked) = scatter_trees() else {
        return;
    };
    let mut run = Run::new(&linked, Scripted::new());
    // No blueprints to draw from: `random(from: trees)` fails the stroke.
    let mut req = meadow(7, 1.0, |_, _| (GRASS, Some(0)));
    req.options[0].1 = Opt::Blueprints(vec![]);
    let Stroke::Error(code, key, args) = stroke(&mut run, "game:scatter_trees", &req) else {
        panic!()
    };
    assert_eq!(
        (code.as_str(), key.as_str()),
        ("patina.fault", "engine.plain")
    );
    assert!(
        args[0].starts_with("text=scripts/scatter_trees.pta:15: "),
        "{args:?}"
    );
}

#[test]
fn an_area_call_needs_its_area_and_its_trait_sets() {
    let Some(linked) = scatter_trees() else {
        return;
    };
    let mut run = Run::new(&linked, Scripted::new());
    let bad = |run: &mut Run<'_>, req: Req| match invoke(
        run,
        "enki:brush",
        "game:scatter_trees",
        &req.bytes(),
    ) {
        Answer::Failed(2, words) => words,
        other => panic!("bad input wanted: {other:?}"),
    };
    let ground = |_, _| (GRASS, Some(0));
    let mut no_area = meadow(7, 1.0, ground);
    no_area.exts.retain(|(t, _)| *t != 6);
    assert!(bad(&mut run, no_area).contains("lacks a tag"));
    let mut no_sets = meadow(7, 1.0, ground);
    no_sets.exts.retain(|(t, _)| *t != 5);
    assert!(bad(&mut run, no_sets).contains("lacks a tag"));
    let mut unsorted = meadow(7, 1.0, ground);
    unsorted.exts[3].1 = area(&[(1, 0, None), (0, 0, None)]);
    assert!(bad(&mut run, unsorted).contains("malformed"));
    let mut two_sets = meadow(7, 1.0, ground);
    two_sets.exts[2].1 = trait_sets(&[&[WATER], &[GRASS]]);
    assert!(bad(&mut run, two_sets).contains("malformed"));
    let mut descending = meadow(7, 1.0, ground);
    descending.exts[2].1 = trait_sets(&[&[WATER, GRASS]]);
    assert!(bad(&mut run, descending).contains("malformed"));
}

#[test]
fn a_stroke_reads_the_world_before_it_and_its_own_writes() {
    let Some(linked) = one(
        "drain.pta",
        "brush Drain {
    let fill: Block = @base:stone
    on stroke(area: BrushArea) {
        for at in area.cells {
            let here = world.block_at(at) ?? continue
            if here.has_trait(@base:liquid) {
                edit.clear(at)
                continue
            }
            edit.set(at, block: fill)
            let now = edit.get(at) ?? continue
            if now != fill { edit.set(at, block: here) }
        }
    }
}
",
    ) else {
        return;
    };
    let mut run = Run::new(&linked, Scripted::new());
    // Stone 5, water 7, dirt 9; air 0. The third target isn't loaded.
    let mut req =
        Req::row(&[9, 7, 9], &[0], &[(0, 0), (5, 1), (7, 2), (9, 3)]).option("fill", Opt::Block(5));
    req.missing = vec![1 << 2];
    req.exts.push((5, trait_sets(&[&[7]])));
    req.exts.push((6, area(&[])));
    assert_eq!(
        stroke(&mut run, "game:drain", &req),
        Stroke::Done {
            writes: vec![([0, 0, 0], 5, 0), ([1, 0, 0], 0, 1)],
            placed: vec![],
        }
    );
    // It names air for `edit.clear`, and asks one trait.
    let d = describe(&mut run, b"enki:brush");
    let named = W::default()
        .uint(1)
        .str("game:drain")
        .uint(1)
        .str("manifold:air")
        .0;
    let traits = W::default()
        .uint(1)
        .str("game:drain")
        .uint(1)
        .str("base:liquid")
        .0;
    let tail = W::default().uint(2).ext(1, &named).ext(4, &traits).0;
    assert!(d.ends_with(&tail), "{d:?}");
}

#[test]
fn placements_are_laid_out_as_enki_reads_them() {
    let Some(linked) = one(
        "stamp.pta",
        "brush Stamp {
    let trees: [Blueprint] = [@game:oak_small]
    on stroke(area: BrushArea) {
        for at in area.cells {
            let tree = trees[0] ?? continue
            if area.contains(at) { edit.place(tree, at: at, turns: 5) }
        }
    }
}
",
    ) else {
        return;
    };
    let mut run = Run::new(&linked, Scripted::new());
    let mut req = Req::row(&[9, 9], &[], &[(9, 3)]).option("trees", Opt::Blueprints(vec![2]));
    req.targets = vec![([1, -1, 0], 0), ([0, 0, 0], 1)];
    req.min = [0, -1, 0];
    req.size = [2, 2, 1];
    req.values = vec![9; 4];
    req.exts.push((6, area(&[])));
    let Answer::Reply(reply) = invoke(&mut run, "enki:brush", "game:stamp", &req.bytes()) else {
        panic!()
    };
    // As `placements_bytes_are_pinned`: blueprint 2 at [1, -1, 0], here one quarter
    // turn (five), index 0; then the second.
    let payload = W::default()
        .uint(2)
        .uint(2)
        .int(1)
        .int(-1)
        .int(0)
        .byte(1)
        .uint(0)
        .uint(2)
        .int(0)
        .int(0)
        .int(0)
        .byte(1)
        .uint(1)
        .0;
    let want = W::default()
        .uint(1)
        .uint(1)
        .uint(0) // Ok
        .uint(0) // no writes
        .uint(0) // more: none
        .uint(1) // one extension
        .ext(7, &payload)
        .0;
    assert_eq!(reply, want);
}
