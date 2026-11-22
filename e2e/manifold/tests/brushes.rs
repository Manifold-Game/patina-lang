//! Rung 16, stage 5: compiled Patina brushes through Enki, the world editor, on the
//! linked engine (the slice). The brush mod is `strata.pta` from the examples with
//! three brushes of the test's own (`enki_support`); Enki is the `enki` link's,
//! built with the engine's cargo-mod. A stroke is sent as Enki's client half sends
//! one, on its `brush` channel, and Enki's replies are read as the player's client
//! receives them (engine E4).
//!
//! - A stroke commits as one transaction and undoes in one step.
//! - The preview is the result: Enki's own brush run over the client's copy of the
//!   mod (its kernel), at the stroke's seed, writes what the server committed.
//! - A fault in a brush's code refuses the stroke with its file and line.
//! - A call past its grant refuses the stroke (`over-grant`, engine E1), and the
//!   brush's next stroke still runs.
//! - The driver wrote the mod's `[[extends]]`.
//! - Stage 7: `scatter_trees.pta`, an `on stroke` brush, places blueprints a pack
//!   ships (Enki's K2) on the stroke's flat ground, skipping water (a
//!   `base:liquid`) and a bank steeper than its 30°, spaced apart; it commits as
//!   one transaction, undoes in one step, and previews what it commits.
//! - Stage 8: a stroke's batches run on job lanes (engine E3, Enki K6). The server
//!   sends strata's batches to its lanes, and they write what the tick path writes,
//!   for the same fuel; Enki's run on one, two and four lanes writes the same.

mod enki_support;
mod support;

use std::collections::BTreeMap;

use enki::protocol::{ScriptReject, ScriptReply};
use enki_brush_api::{OptionValue, OptionValues};
use enki_script::stroke::BrushShape;
use enki_support::{MOD, PLAYERS, Rig, rig};

/// The band `strata.pta` writes at height `y`: its bands, three blocks thick.
fn band(y: i32) -> &'static str {
    ["base:stone", "base:sandstone", "base:red_sandstone"][y.div_euclid(3).rem_euclid(3) as usize]
}

fn floor() -> String {
    format!("{PLAYERS}:floor")
}

/// The box around a sphere dab of radius `r` at `at`, one cell beyond it.
fn around(at: [i32; 3], r: i32) -> ([i32; 3], [i32; 3]) {
    (
        [at[0] - r - 1, at[1] - r - 1, at[2] - r - 1],
        [at[0] + r + 1, at[1] + r + 1, at[2] + r + 1],
    )
}

/// The places whose block differs between two reads of one box.
fn changed(
    before: &[([i32; 3], String)],
    after: &[([i32; 3], String)],
) -> BTreeMap<[i32; 3], String> {
    before
        .iter()
        .zip(after)
        .filter(|(b, a)| b.1 != a.1)
        .map(|(_, a)| (a.0, a.1.clone()))
        .collect()
}

#[test]
fn the_driver_writes_the_mods_extends() {
    let tmp = tempfile::tempdir().unwrap();
    let blocks = tmp.path().join(enki_support::BLOCKS);
    enki_support::blocks_pack(&blocks);
    let dir = tmp.path().join(MOD);
    enki_support::brush_mod(&dir, &blocks);
    let manifest = std::fs::read_to_string(dir.join("mod.toml")).unwrap();
    assert!(
        manifest.ends_with(&format!(
            "{}\n[[extends]]\npoint = \"enki:brush\"\nversion = \"^1.1\"\nfuel = {{ base = 8032, per_row = 1951 }}\n{}\n",
            patina::driver::EXTENDS_BEGIN,
            patina::driver::EXTENDS_END
        )),
        "{manifest}"
    );
    // The hint is worked out from the engine's numbers, which the compiler keeps
    // copies of: the most a kernel call is granted, and the point's rows a call.
    assert_eq!(
        patina_manifold::brushes::CALL_CAP,
        manifold_hook_abi::fuel::CALL_FUEL_CAP
    );
    assert_eq!(
        patina_manifold::brushes::ROWS,
        enki_brush_api::wire::BATCH_TARGETS as u64
    );
}

#[test]
fn strata_through_enki_commits_once_and_undoes_once() {
    let mut rig = rig();
    let at = [0, rig.top - 3, 0];
    let (min, max) = around(at, 3);
    let before = rig.cells(min, max);
    let commits = rig.commits().len();
    // Its options' defaults: the three bands, three blocks thick.
    let reply = rig.stroke(1, "strata", at, 3, 42, OptionValues(Vec::new()));
    let ScriptReply::Committed { changed: n, .. } = reply else {
        panic!("strata's stroke commits: {reply:?}")
    };
    let after = rig.cells(min, max);
    let painted = changed(&before, &after);
    assert!(!painted.is_empty());
    assert_eq!(painted.len() as u64, n, "Enki says what changed");
    for (at, block) in &painted {
        assert_eq!(block, band(at[1]), "a band by its height at {at:?}");
        let was = &before.iter().find(|(p, _)| p == at).unwrap().1;
        assert_eq!(*was, floor(), "air is left: none at {at:?}");
    }
    // One transaction.
    assert_eq!(rig.commits().len(), commits + 1, "{:?}", rig.commits());
    // One undo takes all of it back.
    rig.undo();
    assert_eq!(rig.cells(min, max), before);
}

#[test]
fn the_preview_is_the_result_at_the_strokes_seed() {
    let mut rig = rig();
    let at = [0, rig.top - 3, 0];
    let (min, max) = around(at, 3);
    // The client's copy of the mods, and the world before the stroke as it holds it.
    let side = enki_support::ClientSide::load(&mut rig, false);
    let world = rig.client_world(at, 3);
    let before = rig.cells(min, max);
    let reply = rig.stroke(1, "speckle", at, 3, 1234, OptionValues(Vec::new()));
    assert!(
        matches!(reply, ScriptReply::Committed { .. }),
        "speckle's stroke commits: {reply:?}"
    );
    let result = changed(&before, &rig.cells(min, max));
    assert!(!result.is_empty());
    let ghost = |seed: u64| {
        enki_support::preview(
            &side,
            &world,
            "speckle",
            at,
            BrushShape::Sphere,
            3,
            seed,
            &OptionValues(Vec::new()),
        )
        .changes
    };
    assert_eq!(
        ghost(1234),
        result,
        "the preview at the stroke's seed is the stroke"
    );
    assert_ne!(ghost(1235), result, "another seed previews another stroke");
}

/// A brush's own mask [E3; brush-mask]: over strata's bands, `glaze` turns only the
/// stone and sandstone its mask allows to water, in one transaction that one undo takes
/// back; the preview of the client's copy writes what the server committed; and under
/// the player's tool mask both hold (the tool mask's targets, then the brush's).
#[test]
fn a_brushs_own_mask_paints_only_where_it_holds() {
    let mut rig = rig();
    let at = [0, rig.top - 3, 0];
    let (min, max) = around(at, 3);
    // Bands of stone, sandstone and red sandstone to paint over.
    let reply = rig.stroke(1, "strata", at, 3, 42, OptionValues(Vec::new()));
    assert!(
        matches!(reply, ScriptReply::Committed { .. }),
        "strata's stroke commits: {reply:?}"
    );
    rig.server.step_with(&mut [&mut rig.client], 5).unwrap();
    let side = enki_support::ClientSide::load(&mut rig, false);
    let world = rig.client_world(at, 3);
    let before = rig.cells(min, max);
    let kinds =
        |cells: &[([i32; 3], String)], kind: &str| cells.iter().filter(|(_, b)| b == kind).count();
    assert!(
        kinds(&before, "base:stone") > 0
            && kinds(&before, "base:sandstone") > 0
            && kinds(&before, "base:red_sandstone") > 0,
        "the dab covers all three bands: {before:?}"
    );
    let commits = rig.commits().len();
    let reply = rig.stroke(2, "glaze", at, 3, 7, OptionValues(Vec::new()));
    let ScriptReply::Committed { changed: n, .. } = reply else {
        panic!("glaze's stroke commits: {reply:?}")
    };
    let painted = changed(&before, &rig.cells(min, max));
    assert!(!painted.is_empty());
    assert_eq!(painted.len() as u64, n, "Enki says what changed");
    for (p, block) in &painted {
        assert_eq!(block, "base:water", "glaze writes water at {p:?}");
        let was = &before.iter().find(|(q, _)| q == p).unwrap().1;
        assert!(
            was == "base:stone" || was == "base:sandstone",
            "only where the mask holds: {was} at {p:?}"
        );
    }
    assert_eq!(
        kinds(&rig.cells(min, max), "base:red_sandstone"),
        kinds(&before, "base:red_sandstone"),
        "red sandstone, outside the mask, is left"
    );
    assert_eq!(rig.commits().len(), commits + 1, "{:?}", rig.commits());
    // The preview of the client's copy, at the stroke's seed, is the stroke.
    let ghost = enki_support::preview(
        &side,
        &world,
        "glaze",
        at,
        BrushShape::Sphere,
        3,
        7,
        &OptionValues(Vec::new()),
    )
    .changes;
    assert_eq!(ghost, painted, "the preview is the result");
    // One undo takes it back.
    rig.undo();
    assert_eq!(rig.cells(min, max), before);
    // Under the tool mask `base:sandstone`, the stone the brush's mask allows is left:
    // both masks hold where it paints.
    let reply = rig.stroke_masked(
        3,
        "glaze",
        at,
        3,
        7,
        OptionValues(Vec::new()),
        Some("base:sandstone"),
    );
    assert!(
        matches!(reply, ScriptReply::Committed { .. }),
        "glaze's masked stroke commits: {reply:?}"
    );
    let both = changed(&before, &rig.cells(min, max));
    assert!(!both.is_empty());
    for p in both.keys() {
        let was = &before.iter().find(|(q, _)| q == p).unwrap().1;
        assert_eq!(
            was, "base:sandstone",
            "the tool mask's targets only, at {p:?}"
        );
    }
    assert_eq!(
        both.len(),
        painted
            .keys()
            .filter(|p| before.iter().any(|(q, b)| q == *p && b == "base:sandstone"))
            .count(),
        "every sandstone the unmasked stroke painted"
    );
}

#[test]
fn a_fault_refuses_the_stroke_with_its_line() {
    let mut rig = rig();
    let at = [0, rig.top - 3, 0];
    let (min, max) = around(at, 2);
    let before = rig.cells(min, max);
    let commits = rig.commits().len();
    let reply = rig.stroke(1, "broken", at, 2, 7, OptionValues(Vec::new()));
    let ScriptReply::Rejected {
        reason: ScriptReject::BrushFailed { brush, error },
        ..
    } = reply
    else {
        panic!("the stroke is refused by the brush: {reply:?}")
    };
    assert_eq!(brush, format!("{MOD}:broken"));
    assert_eq!(error.code, "patina.fault");
    let text = format!("{:?}", error.text);
    assert!(text.contains("scripts/broken.pta:4: "), "{text}");
    // Nothing was written.
    assert_eq!(rig.cells(min, max), before);
    assert_eq!(rig.commits().len(), commits);
}

#[test]
fn an_over_grant_refuses_the_stroke_and_the_next_still_runs() {
    let mut rig = rig();
    let at = [0, rig.top - 4, 0];
    let work = |n: i64| OptionValues(vec![("work".into(), OptionValue::Int(n))]);
    // Past its call's grant (the mod's hint, about 8,000,000 a call): 100,000 steps a
    // target.
    // Enki fails the stroke (K5): the same input runs out again, so it is not retried.
    let reply = rig.stroke(1, "toil", at, 4, 1, work(100_000));
    let ScriptReply::Rejected {
        reason: ScriptReject::BrushFailed { brush, error },
        ..
    } = reply
    else {
        panic!("an over-grant refuses the stroke: {reply:?}")
    };
    assert_eq!(brush, format!("{MOD}:toil"));
    assert_eq!(error.code, "over-grant");
    // One strike, not a throttle: the brush's next stroke, in its grant, runs and
    // commits.
    let reply = rig.stroke(2, "toil", at, 2, 1, work(1));
    assert!(
        matches!(reply, ScriptReply::Committed { .. }),
        "the next stroke runs: {reply:?}"
    );
    // And so does another brush of the mod.
    let reply = rig.stroke(3, "strata", at, 2, 1, OptionValues(Vec::new()));
    assert!(matches!(reply, ScriptReply::Committed { .. }), "{reply:?}");
}

/// The ground `scatter_trees.pta` paints on, around x = 0, z = 0 at the floor's top
/// `top`: grass over x and z from -8 to 8; water on the column at (2, 2), its top;
/// and a bank at x from -8 to -5, one block higher each column toward -8, steeper
/// than the brush's 30°.
fn meadow(rig: &mut Rig) -> ([i32; 3], [i32; 3]) {
    let top = rig.top;
    for x in -8..=8 {
        for z in -8..=8 {
            rig.server.set_block([x, top, z], "base:grass").unwrap();
        }
    }
    rig.server.set_block([2, top, 2], "base:water").unwrap();
    for x in -8..=-5 {
        let rise = -4 - x;
        for z in -8..=8 {
            for y in 1..=rise {
                rig.server.set_block([x, top + y, z], "base:grass").unwrap();
            }
        }
    }
    rig.server.step_with(&mut [&mut rig.client], 5).unwrap();
    ([-9, top - 1, -9], [9, top + 12, 9])
}

/// Where a tree stands: a log one above the ground, with ground under it.
fn trunks(cells: &[([i32; 3], String)]) -> Vec<[i32; 3]> {
    let at: BTreeMap<[i32; 3], &str> = cells.iter().map(|(p, b)| (*p, b.as_str())).collect();
    cells
        .iter()
        .filter(|(p, b)| {
            b == "base:oak_log"
                && at
                    .get(&[p[0], p[1] - 1, p[2]])
                    .is_some_and(|under| *under != "base:oak_log")
        })
        .map(|(p, _)| *p)
        .collect()
}

#[test]
fn scatter_trees_previews_what_it_commits_and_skips_water_and_slopes() {
    let mut rig = rig();
    let (min, max) = meadow(&mut rig);
    let top = rig.top;
    let at = [0, top, 0];
    let radius = 8;
    let dense = OptionValues(vec![("density".into(), OptionValue::Float(0.2))]);
    let side = enki_support::ClientSide::load(&mut rig, false);
    let world = rig.client_world(at, radius);
    let before = rig.cells(min, max);
    let commits = rig.commits().len();
    let reply = rig.stroke(1, "scatter_trees", at, radius, 77, dense.clone());
    let ScriptReply::Committed { changed: n, .. } = reply else {
        panic!("scatter_trees' stroke commits: {reply:?}")
    };
    let after = rig.cells(min, max);
    let result = changed(&before, &after);
    assert!(n > 0 && result.len() as u64 == n, "{n} {result:?}");
    let trees = trunks(&after);
    assert!(trees.len() >= 3, "trees, spaced apart: {trees:?}");
    for t in &trees {
        // On flat grass, one above the floor's top: never on the water's column,
        // never on the bank.
        assert_eq!(t[1], top + 1, "a tree on the flat ground: {trees:?}");
        assert_ne!([t[0], t[2]], [2, 2], "no tree on the water");
        assert!(t[0] > -5, "no tree on the bank: {trees:?}");
    }
    for (i, a) in trees.iter().enumerate() {
        for b in &trees[i + 1..] {
            let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
            // 4 m between the points it drew, less the half block each rounds to.
            assert!(dx * dx + dz * dz >= 7, "spaced apart: {a:?} {b:?}");
        }
    }
    // Every block it changed is a tree's.
    for block in result.values() {
        assert!(block == "base:oak_log" || block == "base:leaves", "{block}");
    }
    // One transaction, one undo.
    assert_eq!(rig.commits().len(), commits + 1, "{:?}", rig.commits());
    // The preview, as Enki's client half makes one at the stroke's seed, is the
    // result.
    let ghost = enki_support::preview(
        &side,
        &world,
        "scatter_trees",
        at,
        BrushShape::Sphere,
        radius,
        77,
        &dense,
    );
    assert_eq!(ghost.changes, result, "the preview is the stroke");
    rig.undo();
    assert_eq!(rig.cells(min, max), before);
}

/// Strata over a radius-13 sphere from the floor's lowest layer: 9,171 targets,
/// three batches.
fn three_batches(rig: &Rig) -> ([i32; 3], u16) {
    ([0, rig.top - 7, 0], 13)
}

#[test]
fn strata_on_one_two_and_four_lanes_writes_what_the_tick_writes() {
    let mut rig = rig();
    let side = enki_support::ClientSide::load(&mut rig, true);
    let (at, radius) = three_batches(&rig);
    let world = rig.client_world(at, radius);
    let run = || {
        enki_support::brush_run(
            &side,
            &world,
            "strata",
            at,
            BrushShape::Sphere,
            radius,
            1,
            &OptionValues(Vec::new()),
        )
    };
    let tick = enki_support::tick_run(&side, &world, run());
    assert_eq!(tick.cost.calls, 3, "three batches");
    assert!(tick.cost.fuel.is_some(), "metered");
    assert!(
        tick.changes.iter().any(|(_, b, a)| *b != Some(*a)),
        "strata paints"
    );
    for lanes in [1, 2, 4] {
        let on = side.lanes(lanes);
        let run = enki_support::lane_run(&side, &world, &on, "strata", run());
        assert_eq!(run.on_lanes, 3, "{lanes} lanes: every batch on the lanes");
        assert_eq!(
            run.cost, tick.cost,
            "{lanes} lanes: the tick's calls and fuel"
        );
        assert!(
            run.changes == tick.changes,
            "{lanes} lanes write what the tick writes"
        );
    }
}

#[test]
fn a_stroke_runs_on_the_servers_lanes_as_in_the_tick() {
    let mut rig = rig();
    let side = enki_support::ClientSide::load(&mut rig, true);
    let (at, radius) = three_batches(&rig);
    let world = rig.client_world(at, radius);
    let (min, max) = around(at, i32::from(radius));
    let before = rig.cells(min, max);
    // The tick path's run over the world before the stroke: what the server's lanes
    // must write, for its calls and fuel.
    let tick = enki_support::tick_run(
        &side,
        &world,
        enki_support::brush_run(
            &side,
            &world,
            "strata",
            at,
            BrushShape::Sphere,
            radius,
            1,
            &OptionValues(Vec::new()),
        ),
    );
    let reply = rig.stroke(1, "strata", at, radius, 1, OptionValues(Vec::new()));
    let ScriptReply::Committed {
        changed: n,
        brush: Some(cost),
        ..
    } = reply
    else {
        panic!("strata's stroke commits with its cost: {reply:?}")
    };
    assert_eq!(
        cost, tick.cost,
        "the server's calls and fuel are the tick path's"
    );
    let written: BTreeMap<[i32; 3], String> = tick
        .changes
        .iter()
        .filter(|(_, b, a)| *b != Some(*a))
        .map(|(pos, _, a)| {
            let name = world
                .registry
                .state_string(manifold_world::BlockId::from_raw(*a as u16))
                .expect("a state the server has");
            (*pos, name.to_string())
        })
        .collect();
    let result = changed(&before, &rig.cells(min, max));
    assert_eq!(result.len() as u64, n);
    assert_eq!(
        result, written,
        "the server writes what the tick path writes"
    );
    // The calls ran on the server's lanes: the cost ledger's `(lane)` rows hold them,
    // and no tick-path row does.
    let rows: Vec<(String, u64, u64)> = rig
        .server
        .read_world(|w| {
            w.resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                .entries(Some(MOD))
                .into_iter()
                .filter(|r| r.name.contains("enki:brush/"))
                .map(|r| (r.name.to_string(), r.stats.calls, r.stats.fuel))
                .collect()
        })
        .unwrap();
    let lane = format!("enki:brush/{MOD}:strata (lane)");
    assert!(
        rows.iter().all(|(name, ..)| name.ends_with(&lane)),
        "every call on the lanes: {rows:?}"
    );
    let (calls, fuel) = rows
        .iter()
        .fold((0, 0), |(c, f), (_, calls, fuel)| (c + calls, f + fuel));
    assert_eq!(
        (calls, Some(fuel)),
        (u64::from(cost.calls), cost.fuel),
        "{rows:?}"
    );
}
