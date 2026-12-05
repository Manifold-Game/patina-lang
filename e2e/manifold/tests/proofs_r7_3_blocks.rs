//! Decided rules of blocks only a running engine shows (decision-proofs, unit
//! r7/proofs-3), on the test mod `tests/mods/patina-r7-proofs-3`: its timers
//! (`scripts/timers.pta`), edits (`edits.pta`), tasks (`tasks.pta`) and cells
//! (`cells.pta`), each block put by the test that needs it.
//!
//! - Timers [B4]: `an_exact_timer_runs_each_block_on_its_positions_phase`,
//!   `a_tilde_timer_is_one_shared_timer_whose_waits_spread_as_a_chance_each_tick`,
//!   `a_range_timer_draws_each_blocks_wait_in_its_range`,
//!   `a_blocks_timer_phase_comes_from_the_world_seed`,
//!   `a_blocks_timer_runs_only_while_its_chunk_is_loaded`.
//! - `a_records_cells_past_eight_reruns_run_in_the_next_tick` (blocks-1): of 14 cells
//!   in one record, 12 fail; the two that don't still run, at both ends of the record.
//! - Edits [B6]: `a_cell_going_a_to_b_to_a_in_one_tick_makes_no_event`,
//!   `busy_is_a_chunk_still_applying_an_earlier_edit`.
//! - Catch-up [B5]:
//!   `a_catch_ups_edit_into_an_unloaded_cell_fails_cleanly_and_server_off_time_is_capped`.
//! - Tasks: `a_blocks_task_is_saved_with_its_chunk`,
//!   `a_blocks_task_is_cancelled_when_its_cell_changes_type`,
//!   `a_chunk_keeps_at_most_256_block_tasks`,
//!   `a_chunk_keeps_at_most_1_mib_of_block_tasks`.
//! - Cells [B3]: `the_same_cells_component_on_an_entity_keeps_its_cells_there`,
//!   `a_blocks_cells_record_is_made_at_the_first_put_kept_emptied_and_dropped_with_its_type`,
//!   `a_put_into_a_broken_blocks_cells_is_refused`,
//!   `a_give_into_a_broken_blocks_container_is_refused_and_one_nobody_hears_spills_at_the_break`,
//!   `a_removed_record_is_kept_only_for_the_walk_of_its_blocks_on_broken`.
//! - Gifts [B7]: `a_full_bag_fails_a_give_and_custody_waits_for_the_next_login`.
//! - Screens [E3]: `a_block_screens_close_runs_on_the_cells_type_at_the_close_as_the_mod`:
//!   the urn's screen, open on its cell, closes after the cell became a vase: the
//!   vase hears it, and its edit applies as the mod, which may not act as a player.

mod proofs_r7_3_rig;
mod support;

use manifold_world::WorldSpaceId;
use manifold_world::chunk::BlockPos;
use proofs_r7_3_rig::{MOD, Rig, rig_seeded, rig_with};

/// The player's bag: one slot, which any mod may put into.
const POUCH_LAYOUT: &str = r#"[
    ContainerLayout(
        id: "patina-e2e-r7-proofs-3:pouch",
        hosts: [Entity],
        audience: Owner,
        acl: Entries([
            (principal: Owner, allow: [View, Deposit, Withdraw, Manage]),
            (principal: Anyone, allow: [Deposit]),
        ]),
        sections: [
            Section(name: "pouch", topology: List(1)),
        ],
        aliases: {},
    ),
]
"#;
const POUCH: &str = "\"manifold-item:container\": (layout: \"patina-e2e-r7-proofs-3:pouch\")";
/// The ground spills land on: the world's drop archetype.
const DROP: &str = r#"Archetype(id: "patina-e2e-r7-proofs-3:item_drop", persistence: Saved,
    spatial_layers: ["patina-e2e-r7-proofs-3:item"], bounds_radius: 0.25,
    components: { "manifold-sim:position": () })
"#;
const DROP_LAYER: &str = "SpatialLayer(id: \"patina-e2e-r7-proofs-3:item\")\n";
const DROP_CONFIG: &str = r#"[ Patch(target: "manifold:config", ops: [
    Set(path: ["drop_archetype"], value: Some("patina-e2e-r7-proofs-3:item_drop")),
]) ]
"#;
const SHARD: &str = "patina-r7-proofs-3:shard";

/// The rig with a one-slot bag and a ground.
fn items_rig() -> Rig {
    rig_with(
        &[POUCH],
        &[
            ("data/container_layouts/pouch.ron", POUCH_LAYOUT),
            ("data/archetypes/item_drop.ron", DROP),
            ("data/spatial-layers/item.ron", DROP_LAYER),
            ("data/gameplay/config.update.ron", DROP_CONFIG),
        ],
        &[],
    )
}

fn plain() -> Rig {
    rig_with(&[], &[], &[])
}

/// A row of `n` cells along x in the player's chunk, at their feet's height, on a
/// line of z the player doesn't stand on.
fn row(r: &Rig, n: i32) -> Vec<[i32; 3]> {
    let c = r.chunk_corner();
    let pz = r.at.z.floor() as i32;
    let z = if pz == c[2] + 8 { c[2] + 9 } else { c[2] + 8 };
    (0..n).map(|i| [c[0] + i, c[1], z]).collect()
}

/// Step `ticks` ticks one at a time, reading the counts of `cells` after each: for
/// each cell, the server ticks it ran at (a run a count step; two in one tick are the
/// tick twice).
fn watch_runs(r: &mut Rig, cells: &[[i32; 3]], ticks: u32) -> Vec<Vec<u64>> {
    let mut last = r.counts(cells);
    let mut runs = vec![Vec::new(); cells.len()];
    for _ in 0..ticks {
        r.ticks(1);
        let now = r.counts(cells);
        let tick = r.server.tick();
        for (i, (a, b)) in last.iter().zip(&now).enumerate() {
            let d = (b - a).rem_euclid(16);
            for _ in 0..d {
                runs[i].push(tick);
            }
        }
        last = now;
    }
    runs
}

fn waits(runs: &[u64]) -> Vec<u64> {
    runs.windows(2).map(|w| w[1] - w[0]).collect()
}

/// Each cell's exact timer phase: the tick of its runs modulo `every`, which every
/// run keeps.
fn phases(runs: &[Vec<u64>], every: u64) -> Vec<u64> {
    runs.iter()
        .map(|r| {
            assert!(r.len() >= 3, "it ran: {r:?}");
            assert!(waits(r).iter().all(|&w| w == every), "exactly: {r:?}");
            r[0] % every
        })
        .collect()
}

#[test]
fn an_exact_timer_runs_each_block_on_its_positions_phase() {
    let mut r = plain();
    let cells = row(&r, 8);
    for &c in &cells {
        r.put(c, "exact");
    }
    let runs = watch_runs(&mut r, &cells, 40);
    let ph = phases(&runs, 4);
    eprintln!("phases {ph:?}");
    let mut distinct = ph.clone();
    distinct.sort();
    distinct.dedup();
    assert!(distinct.len() >= 2, "not every block together: {ph:?}");
    // Put again, the block keeps its phase: nothing stored, the position's.
    r.put(cells[0], "stone");
    r.put(cells[0], "exact");
    let again = watch_runs(&mut r, &cells[..1], 20);
    assert_eq!(phases(&again, 4)[0], ph[0], "the position's phase");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_tilde_timer_is_one_shared_timer_whose_waits_spread_as_a_chance_each_tick() {
    let mut r = plain();
    let cells = row(&r, 16);
    let before = r.tick_stats().groups;
    r.put(cells[0], "spread");
    let one = r.tick_stats().groups;
    assert_eq!(one, before + 1, "one group for the chunk's spread blocks");
    for &c in &cells[1..] {
        r.put(c, "spread");
    }
    assert_eq!(r.tick_stats().groups, one, "sixteen blocks, still one timer");
    let runs = watch_runs(&mut r, &cells, 2000);
    let all: Vec<u64> = runs.iter().flat_map(|r| waits(r)).collect();
    let n = all.len() as f64;
    let mean = all.iter().sum::<u64>() as f64 / n;
    let under = all.iter().filter(|&&w| (w as f64) < 0.7 * 10.0).count() as f64 / n;
    let over = all.iter().filter(|&&w| (w as f64) > 3.0 * 10.0).count() as f64 / n;
    eprintln!("{} waits: mean {mean:.2}, under 0.7 {under:.3}, over 3x {over:.3}", all.len());
    assert!(all.len() > 2000, "{}", all.len());
    assert!((8.5..=11.5).contains(&mean), "about every 10 ticks: {mean}");
    assert!((0.38..=0.62).contains(&under), "half the waits under 0.7: {under}");
    assert!((0.02..=0.10).contains(&over), "1 in 20 over 3 times: {over}");
    for (i, r) in runs.iter().enumerate() {
        assert!(r.len() > 100, "every block runs: {i} {}", r.len());
    }
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_range_timer_draws_each_blocks_wait_in_its_range() {
    let mut r = plain();
    let cells = row(&r, 6);
    for &c in &cells {
        r.put(c, "ranged");
    }
    let runs = watch_runs(&mut r, &cells, 300);
    let mut seen = std::collections::BTreeSet::new();
    for run in &runs {
        let w = waits(run);
        assert!(w.len() >= 20, "{run:?}");
        assert!(w.iter().all(|w| (6..=10).contains(w)), "in 6..10: {w:?}");
        seen.extend(w);
    }
    eprintln!("waits seen {seen:?}");
    assert!(seen.len() >= 4, "drawn, not fixed: {seen:?}");
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// The exact timer's phases of eight cells at the same places of a world of `seed`.
fn phases_with_seed(seed: u64) -> Vec<u64> {
    let mut r = rig_seeded(&[], &[], &[], seed);
    let cells = row(&r, 8);
    for &c in &cells {
        r.put(c, "exact");
    }
    let runs = watch_runs(&mut r, &cells, 24);
    let ph = phases(&runs, 4);
    r.server.shutdown().unwrap();
    ph
}

#[test]
fn a_blocks_timer_phase_comes_from_the_world_seed() {
    let a = phases_with_seed(7);
    let b = phases_with_seed(7);
    let c = phases_with_seed(8);
    eprintln!("seed 7 {a:?}, again {b:?}, seed 8 {c:?}");
    assert_eq!(a, b, "the same seed, the same phases");
    assert_ne!(a, c, "another seed, others");
}

/// Whether the default world holds the chunk of `at`.
fn loaded(r: &mut Rig, at: [i32; 3]) -> bool {
    r.server
        .with_world(move |world| {
            let coord = BlockPos::new(at[0], at[1], at[2]).to_chunk_coord();
            world
                .resource::<manifold_world::WorldSpaces>()
                .space(WorldSpaceId::DEFAULT)
                .is_some_and(|s| s.is_chunk_loaded(coord))
        })
        .unwrap()
}

#[test]
fn a_blocks_timer_runs_only_while_its_chunk_is_loaded() {
    let mut r = plain();
    let rate = r.rate();
    let at = r.cell_at(3, 3);
    r.put(at, "tally");
    r.ticks(2 * rate);
    let tallies = |r: &mut Rig| r.world_log()[9];
    let ran = tallies(&mut r);
    assert!(ran > 0, "it runs while loaded");
    // The player walks far off: the chunk leaves.
    let home = r.at;
    let body = r.body;
    support::place(&mut r.server, body, home + glam::Vec3::new(3000.0, 0.0, 0.0));
    let mut gone = false;
    for i in 0..(120 * rate) {
        r.ticks(1);
        if i % (10 * rate) == 0 {
            let p = support::position(&mut r.server, body);
            eprintln!("tick {i}: body at {p}, loaded {}", loaded(&mut r, at));
        }
        if !loaded(&mut r, at) {
            gone = true;
            break;
        }
    }
    assert!(gone, "the chunk unloaded with the player away");
    let left = tallies(&mut r);
    r.ticks(4 * rate);
    assert_eq!(tallies(&mut r), left, "no runs while the chunk is away");
    // Back: it loads and runs again.
    support::place(&mut r.server, body, home);
    let mut back = false;
    for _ in 0..(60 * rate) {
        r.ticks(1);
        if loaded(&mut r, at) {
            back = true;
            break;
        }
    }
    assert!(back, "the chunk loaded with the player back");
    let again = tallies(&mut r);
    r.ticks(2 * rate);
    assert!(tallies(&mut r) > again, "it runs again once loaded");
    r.server.shutdown().unwrap();
}

#[test]
fn a_records_cells_past_eight_reruns_run_in_the_next_tick() {
    let mut r = plain();
    let cells = row(&r, 14);
    for &c in &cells[1..13] {
        r.server
            .set_block([c[0], c[1] - 1, c[2]], &format!("{MOD}:water"))
            .unwrap();
    }
    for &c in &cells {
        r.put(c, "rerun");
    }
    let runs = watch_runs(&mut r, &cells, 100);
    for (i, run) in runs.iter().enumerate() {
        eprintln!("cell {i}: {run:?}");
    }
    let (first, last) = (&runs[0], &runs[13]);
    assert!(first.len() >= 8, "the first good cell runs: {first:?}");
    assert!(last.len() >= 8, "the last good cell runs too: {last:?}");
    for run in &runs[1..13] {
        assert!(run.is_empty(), "a failing cell keeps nothing: {run:?}");
    }
    r.server.shutdown().unwrap();
}

#[test]
fn a_cell_going_a_to_b_to_a_in_one_tick_makes_no_event() {
    let mut r = plain();
    let cells = row(&r, 3);
    r.put(cells[2], "watcher");
    r.put(cells[0], "flicker");
    r.ticks(100);
    r.no_problems();
    assert_eq!(
        r.server.block_at(cells[1]).unwrap().as_deref(),
        Some("manifold:air"),
        "back to air"
    );
    assert_eq!(r.counts(&cells[2..]), [0], "no event for stone and back");
    // A change that stays is heard (the flicker gone, so nothing changes it back).
    r.server
        .set_block(cells[0], "manifold:air")
        .unwrap();
    r.ticks(2);
    let before = r.counts(&cells[2..]);
    r.server
        .set_block(cells[1], &format!("{MOD}:stone"))
        .unwrap();
    r.ticks(4);
    assert_eq!(r.counts(&cells[2..]), [before[0] + 1], "a change heard");
    r.server.shutdown().unwrap();
}

#[test]
fn busy_is_a_chunk_still_applying_an_earlier_edit() {
    let mut r = plain();
    let cells = row(&r, 1);
    let at = cells[0];
    let above = [at[0], at[1] + 1, at[2]];
    let lock = |r: &mut Rig, on: bool| {
        r.server
            .with_world(move |world| {
                let coord = BlockPos::new(at[0], at[1], at[2]).to_chunk_coord();
                let spaces = world.resource_mut::<manifold_world::WorldSpaces>();
                let space = spaces.space_mut(WorldSpaceId::DEFAULT).unwrap();
                if on {
                    space.lock_writes(coord);
                } else {
                    space.unlock_writes(coord);
                }
            })
            .unwrap();
    };
    r.server.set_block(at, &format!("{MOD}:pusher")).unwrap();
    r.ticks(2);
    lock(&mut r, true);
    r.ticks(40);
    let busy = r.world_log()[0];
    eprintln!("busy {busy}");
    assert!(busy >= 2, "each run is told busy: {busy}");
    lock(&mut r, false);
    r.ticks(30);
    assert_eq!(
        r.server.block_at(above).unwrap().as_deref(),
        Some(format!("{MOD}:stone").as_str()),
        "unlocked, the edit applies"
    );
    assert_eq!(r.world_log()[0], busy, "and nothing more is busy");
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// Set the world's offline credit, in hours.
fn credit(r: &mut Rig, hours: i64) {
    r.server
        .with_world(move |world| {
            use manifold_engine::world::{GameRules, RuleScope, RuleValue};
            world
                .resource_mut::<GameRules>()
                .set(
                    RuleScope::World,
                    GameRules::OFFLINE_CREDIT,
                    RuleValue::Int(hours),
                )
                .unwrap();
        })
        .unwrap();
    r.ticks(2);
}

#[test]
fn a_catch_ups_edit_into_an_unloaded_cell_fails_cleanly_and_server_off_time_is_capped() {
    let mut r = plain();
    let at = row(&r, 1)[0];
    r.put(at, "hive");
    credit(&mut r, 0);
    let mut r = r.restart_after(std::time::Duration::from_secs(4));
    r.ticks(4);
    // calls, missed, far
    let none = r.world_log()[3..6].to_vec();
    eprintln!("no credit: {none:?}");
    assert_eq!(none[1], 0, "no server-off time credited: {none:?}");
    credit(&mut r, 1);
    let mut r = r.restart_after(std::time::Duration::from_secs(4));
    r.ticks(4);
    let some = r.world_log()[3..6].to_vec();
    eprintln!("an hour's credit: {some:?}");
    assert!(
        (2..=7).contains(&(some[1] - none[1])),
        "the four seconds off, credited: {some:?}"
    );
    assert!(some[2] >= 1, "the far edit was refused as unloaded: {some:?}");
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// The mod's block tasks, as the engine keeps them.
fn block_tasks(r: &mut Rig) -> usize {
    r.server
        .with_world(|world| {
            manifold_server_state::block_tasks::records(world)
                .into_iter()
                .filter(|(_, rec, _)| rec.module == MOD)
                .count()
        })
        .unwrap()
}

/// How often a kiln finished its firing (the world's log).
fn fired(r: &mut Rig) -> i64 {
    r.world_log()[8]
}

#[test]
fn a_blocks_task_is_saved_with_its_chunk() {
    let mut r = plain();
    let at = row(&r, 1)[0];
    r.put(at, "kiln");
    r.use_block(at);
    r.ticks(5);
    assert_eq!(fired(&mut r), 0, "waiting");
    assert_eq!(block_tasks(&mut r), 1);
    let mut r = r.restart_after(std::time::Duration::ZERO);
    assert_eq!(block_tasks(&mut r), 1, "loaded back with its chunk");
    let rate = r.rate();
    r.ticks(3 * rate);
    assert_eq!(fired(&mut r), 1, "and it finished");
    assert_eq!(block_tasks(&mut r), 0);
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_blocks_task_is_cancelled_when_its_cell_changes_type() {
    let mut r = plain();
    let at = row(&r, 1)[0];
    r.put(at, "kiln");
    r.use_block(at);
    r.ticks(5);
    assert_eq!(block_tasks(&mut r), 1);
    assert_eq!(r.world_log()[1], 0, "no defer yet");
    r.put(at, "stone");
    let rate = r.rate();
    r.ticks(3 * rate);
    assert_eq!(block_tasks(&mut r), 0, "cancelled");
    assert_eq!(r.world_log()[1], 1, "its defer ran");
    assert_eq!(fired(&mut r), 0, "and it never finished");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_chunk_keeps_at_most_256_block_tasks() {
    let mut r = plain();
    let c = r.chunk_corner();
    let mut n = 0;
    'fill: for y in [c[1] + 3, c[1] + 4] {
        for x in 0..16 {
            for z in 0..16 {
                r.server
                    .set_block([c[0] + x, y, c[2] + z], &format!("{MOD}:napper"))
                    .unwrap();
                n += 1;
                if n == 257 {
                    break 'fill;
                }
            }
        }
    }
    r.ticks(6);
    assert_eq!(block_tasks(&mut r), 256, "256 tasks kept");
    let failed = r.failures();
    eprintln!("{failed:#?}");
    assert_eq!(
        failed.iter().map(|f| f.1).sum::<u32>(),
        1,
        "the 257th start failed its run: {failed:#?}"
    );
    assert!(failed[0].0.contains("256"), "in words: {}", failed[0].0);
    r.server.shutdown().unwrap();
}

#[test]
fn a_chunk_keeps_at_most_1_mib_of_block_tasks() {
    let mut r = plain();
    let c = r.chunk_corner();
    let mut n = 0;
    'fill: for y in [c[1] + 3, c[1] + 4] {
        for x in 0..16 {
            for z in 0..16 {
                r.server
                    .set_block([c[0] + x, y, c[2] + z], &format!("{MOD}:glutton"))
                    .unwrap();
                n += 1;
                if n == 160 {
                    break 'fill;
                }
            }
        }
    }
    r.ticks(6);
    let kept = block_tasks(&mut r);
    let failed = r.failures();
    eprintln!("kept {kept}: {failed:#?}");
    // Each holds an 8 KiB string: about 127 fit in 1 MiB, far under 256 tasks.
    assert!((100..160).contains(&kept), "the bytes cap, not the count: {kept}");
    assert_eq!(
        failed.iter().map(|f| f.1).sum::<u32>() as usize,
        160 - kept,
        "every start past the cap failed its run: {failed:#?}"
    );
    assert!(
        failed[0].0.contains("bytes"),
        "in words: {}",
        failed[0].0
    );
    r.server.shutdown().unwrap();
}

#[test]
fn the_same_cells_component_on_an_entity_keeps_its_cells_there() {
    let mut r = items_rig();
    let hoarder = r.spawn("hoarder", 2.0);
    r.ticks(4);
    let ada = r.ada();
    let before = r.ledger().len();
    r.request(ada, hoarder, "hoarder", "fill", vec![], false)
        .expect("asked");
    r.ticks(4);
    r.no_problems();
    let fill: Vec<String> = r.ledger()[before..].to_vec();
    for e in &fill {
        eprintln!("fill: {e}");
    }
    assert_eq!(fill.len(), 2, "the coins and the shards: {fill:#?}");
    for e in &fill {
        assert!(
            e.contains("host: Entity(") && e.contains("section: \"patina-r7-proofs-3:stash\""),
            "minted into the entity's own stash cells, not a block's: {e}"
        );
    }
    r.server.shutdown().unwrap();
}

#[test]
fn a_blocks_cells_record_is_made_at_the_first_put_kept_emptied_and_dropped_with_its_type() {
    let mut r = items_rig();
    let at = row(&r, 1)[0];
    let cells = "manifold-item:cells";
    r.put(at, "pot");
    assert!(r.component_at(at, cells).is_none(), "none with the block");
    r.use_block(at);
    r.ticks(4);
    let filled = r.component_at(at, cells);
    eprintln!("filled {filled:?}");
    assert!(filled.is_some(), "made at the first put");
    r.use_block(at);
    r.ticks(4);
    let emptied = r.component_at(at, cells);
    eprintln!("emptied {emptied:?}");
    assert!(emptied.is_some(), "kept when emptied");
    assert_ne!(emptied, filled, "emptied");
    r.no_problems();
    r.put(at, "stone");
    r.ticks(4);
    assert!(r.component_at(at, cells).is_none(), "gone with its type");
    r.server.shutdown().unwrap();
}

#[test]
fn a_put_into_a_broken_blocks_cells_is_refused() {
    let mut r = items_rig();
    let at = row(&r, 1)[0];
    r.put(at, "jar");
    r.use_block(at);
    r.ticks(4);
    r.no_problems();
    let filled = r.ledger().len();
    r.break_as_player(at);
    r.ticks(8);
    let failed = r.failures();
    eprintln!("{failed:#?}");
    assert_eq!(failed.len(), 1, "its on broken failed: {failed:#?}");
    assert!(failed[0].0.contains("cells.broken"), "{}", failed[0].0);
    let broke = r.ledger()[filled..].to_vec();
    for e in &broke {
        eprintln!("break: {e}");
    }
    assert!(
        broke.iter().any(|e| e.contains("Ground") && e.contains(SHARD)),
        "what it held dropped: {broke:#?}"
    );
    let custody = r.custody();
    assert!(
        custody
            .iter()
            .any(|c| c.starts_with("LostAndFound") && c.contains("coins")),
        "its coins in lost-and-found: {custody:#?}"
    );
    r.server.shutdown().unwrap();
}

#[test]
fn a_give_into_a_broken_blocks_container_is_refused_and_one_nobody_hears_spills_at_the_break() {
    let mut r = items_rig();
    let cells = row(&r, 3);
    let (boxed, bin) = (cells[0], cells[2]);
    r.put(boxed, "box");
    r.put(bin, "bin");
    r.use_block(boxed);
    r.use_block(bin);
    r.ticks(4);
    r.no_problems();
    let filled = r.ledger().len();
    r.break_as_player(bin);
    r.ticks(1);
    let at_break = r.ledger()[filled..].to_vec();
    for e in &at_break {
        eprintln!("bin: {e}");
    }
    assert!(
        at_break
            .iter()
            .any(|e| e.contains("Ground") && e.contains(SHARD) && e.contains("count: 3")),
        "the bin spilled at its break: {at_break:#?}"
    );
    let filled = r.ledger().len();
    r.break_as_player(boxed);
    r.ticks(8);
    let failed = r.failures();
    eprintln!("{failed:#?}");
    assert_eq!(failed.len(), 1, "the box's on broken failed: {failed:#?}");
    let broke = r.ledger()[filled..].to_vec();
    for e in &broke {
        eprintln!("box: {e}");
    }
    assert!(
        broke
            .iter()
            .any(|e| e.contains("Ground") && e.contains(SHARD) && e.contains("count: 3")),
        "the box's three spilled after: {broke:#?}"
    );
    assert!(
        !broke.iter().any(|e| e.contains("box broken")),
        "nothing was given to it: {broke:#?}"
    );
    r.server.shutdown().unwrap();
}

/// Whether the engine keeps the record of `mark` of a block broken at `at`.
fn kept(r: &mut Rig, at: [i32; 3]) -> bool {
    r.server
        .with_world(move |world| {
            manifold_server_state::block_events::broken_component_at(
                world,
                WorldSpaceId::DEFAULT,
                BlockPos::new(at[0], at[1], at[2]),
                "patina-r7-proofs-3:mark",
            )
            .expect("a known component")
            .is_some()
        })
        .unwrap()
}

#[test]
fn a_removed_record_is_kept_only_for_the_walk_of_its_blocks_on_broken() {
    let mut r = items_rig();
    let cells = row(&r, 3);
    let (keep, plain) = (cells[0], cells[2]);
    r.put(keep, "keep");
    r.put(plain, "plain");
    assert!(r.component_at(keep, "patina-r7-proofs-3:mark").is_some());
    assert!(r.component_at(plain, "patina-r7-proofs-3:mark").is_some());
    r.break_as_player(keep);
    r.break_as_player(plain);
    let mut seen = Vec::new();
    for _ in 0..8 {
        r.ticks(1);
        seen.push((kept(&mut r, keep), kept(&mut r, plain)));
    }
    eprintln!("kept {seen:?}");
    let held: Vec<usize> = (0..seen.len()).filter(|&i| seen[i].0).collect();
    assert!(!held.is_empty(), "kept for its on broken: {seen:?}");
    assert!(
        held.windows(2).all(|w| w[1] == w[0] + 1),
        "one stretch: {seen:?}"
    );
    assert!(!seen.last().unwrap().0, "and then not: {seen:?}");
    assert!(
        seen.iter().all(|s| !s.1),
        "nobody hears the plain block break: {seen:?}"
    );
    // kept, broken
    assert_eq!(r.world_log()[6..8], [1, 1], "its on broken read it");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_full_bag_fails_a_give_and_custody_waits_for_the_next_login() {
    let mut r = items_rig();
    let giver = r.spawn("giver", 2.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, giver, "giver", "remember", vec![], false)
        .expect("asked");
    r.ticks(4);
    let body = r.body;
    let lasting = r.durable(body);

    // Away: Bo stands in, and asks for her gift.
    let identity = r.player.identity();
    let bo = r.server.join("bo").expect("bo joins");
    let bo_peer = bo.player_id().expect("accepted");
    std::mem::replace(&mut r.player, bo).leave();
    for _ in 0..400 {
        r.ticks(1);
        if !r.alive(body) {
            break;
        }
    }
    assert!(!r.alive(body), "the body left with her");
    let bo_sender = r.sender(bo_peer);
    r.request(bo_sender, giver, "giver", "pay", vec![], false)
        .expect("asked");
    r.ticks(4);
    let custody = r.custody();
    eprintln!("custody {custody:#?}");
    assert!(
        custody.iter().any(|c| c.contains(SHARD)),
        "all of it in custody for her: {custody:#?}"
    );

    let back = r.server.join_as("ada", &identity).expect("ada joins again");
    let peer = back.player_id().expect("accepted");
    std::mem::replace(&mut r.player, back).leave();
    let mut body = None;
    for _ in 0..400 {
        r.ticks(1);
        if let Some(b) = r.by_id(lasting) {
            body = Some(b);
            break;
        }
    }
    r.body = body.expect("her body is back");
    r.peer = peer;
    r.ticks(20);
    assert_eq!(r.held(SHARD), 3, "claimed at her login");
    assert!(
        !r.custody().iter().any(|c| c.contains(SHARD)),
        "nothing left in custody"
    );
    // The bag's one slot holds three: sixteen more don't fit, and the give fails.
    let ada = r.ada();
    r.request(ada, giver, "giver", "give", vec![], false)
        .expect("asked");
    r.ticks(4);
    assert_eq!(r.ints(giver, "giver--public"), [1], "the give failed .full");
    assert_eq!(r.held(SHARD), 3, "and the bag is as it was");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_block_screens_close_runs_on_the_cells_type_at_the_close_as_the_mod() {
    let mut r = plain();
    let cells = row(&r, 3);
    let (at, stamp) = (cells[0], cells[2]);
    let stone = Some(format!("{MOD}:stone"));
    r.put(at, "urn");
    r.use_block(at);
    r.ticks(4);
    let uuid = r.uuid();
    assert!(r.screen_open(uuid, "urn"), "the urn's screen is open on its cell");
    r.no_problems();
    // The cell changes type while its screen is open; then the screen closes.
    r.put(at, "vase");
    if r.screen_open(uuid, "urn") {
        assert!(r.close_screen(uuid, "urn"));
    }
    r.ticks(6);
    assert!(!r.screen_open(uuid, "urn"), "closed");
    r.no_problems();
    assert_eq!(
        r.server.block_at([at[0], at[1] + 1, at[2]]).unwrap(),
        stone,
        "the vase heard the close, and its edit, the mod's, applied"
    );
    // A use's edit is the player's, which the mod may not make.
    r.put(stamp, "stamp");
    r.use_block(stamp);
    r.ticks(4);
    assert_ne!(
        r.server.block_at([stamp[0], stamp[1] + 1, stamp[2]]).unwrap(),
        stone,
        "the stamp's edit was refused"
    );
    let failed = r.failures();
    eprintln!("{failed:#?}");
    assert!(
        failed.iter().any(|f| f.0.contains("act-as-player")),
        "as the player: {failed:#?}"
    );
    r.server.shutdown().unwrap();
}
