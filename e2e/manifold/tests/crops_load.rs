//! Rung 11 under load, in a headless Manifold server: what the nightbloom's runs
//! cost, and its growth tick over many blooms. Printed for the report
//! (`docs/slice-11-report.md`); the fuel of each run and of a tick is gated at what
//! was measured and a tenth. Times mean something only at release, the test binary
//! pinned to the laptop's full-speed cores (`taskset -c 0-3`) and the machine
//! otherwise idle; they are printed, not gated.
//!
//! The nightbloom is the example's (`tests/mods/patina-crops`), its `grow_time`
//! set in the definition each test copies: a second for the runs, the example's
//! eight minutes for the growth tick.
//!
//! - `what_each_run_costs`: a growth run that grows (at night, near water), one that
//!   returns by day, one at stage 4 (it spreads when its draw lands on an empty cell
//!   over grass), a use at stage 4 (a mint, a receive, a write), and a catch-up
//!   (the server off ten seconds, with the world's offline credit set). Each is the
//!   fuel the engine's ledger charges the run's label, for each run.
//! - `the_growth_tick`: 1, 1,000 and 100,000 blooms at night near water, at the
//!   example's 8-minute mean, over a window of 2,400 ticks: the fuel a tick of the
//!   block system in the mean and at its worst, and a tick's time. The draws are
//!   seeded, so the counts repeat.
//! - `a_stress_figure`: 100,000 blooms at a 5 s mean, about 1,000 runs a tick, near
//!   the engine's run budget and past its edit-apply budget: what a creator sees.
//! - `a_chunk_catching_up`: 1,000 blooms in one chunk, the server off ten seconds:
//!   the fuel of their catch-ups in the one tick they run.
//!
//! Run it one test at a time (`--test-threads 1`).

mod support;

use std::path::Path;
use std::sync::Arc;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use manifold_world::{BlockPos, BlockRegistry, WorldSpaceId};
use support::{Session, copy_sources, player_pack};

const CROPS: &str = "patina-crops";
const PACK: &str = "patina-e2e-crops";
const BLOOM: &str = "patina-crops:nightbloom";
const WATER: &str = "patina-crops:water";
const GRASS: &str = "patina-crops:grass";
const POUCH: &str = "patina-e2e-crops:pouch";
const POUCH_LAYOUT: &str = r#"[
    ContainerLayout(
        id: "patina-e2e-crops:pouch",
        hosts: [Entity],
        audience: Owner,
        acl: Entries([
            (principal: Owner, allow: [View, Deposit, Withdraw, Manage]),
            (principal: Anyone, allow: [Deposit]),
        ]),
        sections: [
            Section(name: "pouch", topology: List(9)),
        ],
        aliases: {},
    ),
]
"#;

/// Each run's fuel as measured at release against engine `bc0cc1761`
/// (`what_each_run_costs`); each gate is a tenth over, rounded down.
/// Re-set by perf-opt-1 (2026-11-19, engine `d3bc73a70b`, release, pinned): each the
/// lower of its pin and that run's measure, so no gate rose (the compiler's
/// optimiser, integer checks, map index and inlining).
const RUNS: [(&str, u64); 5] = [
    ("a growth run that grows", 730),
    ("a growth run that returns by day", 281),
    // 612 from perf/cost-items (2026-11-21, engine `cf51a64ea5`, release, pinned):
    // the petal setting's key is fetched when the run reads it (criterion 4's C05).
    ("a growth run at stage 4", 612),
    ("a use at stage 4", 584),
    ("a catch-up run", 370),
];
/// The block system's fuel a tick at 1, 1,000 and 100,000 blooms, the mean over
/// the window, as measured (`the_growth_tick`).
/// Re-set by perf-opt-1 (2026-11-19, engine `d3bc73a70b`, release, pinned): each the
/// lower of its pin and that run's measure, so no gate rose (the compiler's
/// optimiser, integer checks, map index and inlining).
/// Re-set by perf/cost-items (2026-11-21, engine `cf51a64ea5`, release, pinned): each
/// the lower of its pin and that run's measure, so no gate rose (criterion 4's cost
/// items: a block's settings' keys fetched when read; the compare eight bytes at a time).
const TICKS: [(usize, u64); 3] = [(1, 1), (1_000, 172), (100_000, 9_209)];
/// A chunk of 1,000 catching up: its catch-ups' fuel in all.
/// Re-set by perf-opt-1 (2026-11-19, engine `d3bc73a70b`, release, pinned): each the
/// lower of its pin and that run's measure, so no gate rose (the compiler's
/// optimiser, integer checks, map index and inlining).
const CATCH_UP_1000: u64 = 390_744;

fn profile() -> &'static str {
    if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    }
}

/// `fuel` held to the gate a tenth over `measured` (none while 0: not yet set).
fn gated(what: &str, fuel: u64, measured: u64) {
    if measured == 0 {
        eprintln!("gate: {what}: {fuel} (no gate yet)");
        return;
    }
    let gate = measured + measured / 10;
    eprintln!("gate: {what}: {fuel} (gate {gate}, measured {measured})");
    assert!(fuel <= gate, "{what}: {fuel} fuel is over its gate {gate}");
}

struct Rig {
    #[allow(dead_code)]
    crops: Session,
    server: Server,
    presser: Presser,
    peer: u64,
    body: (u64, u64),
    at: glam::Vec3,
    tmp: tempfile::TempDir,
}

/// The crops mod with `grow_time` seconds in its definition, served.
fn rig(grow_time: f64) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(CROPS);
    copy_sources(CROPS, &dir);
    let def = dir.join("assets/blocks/nightbloom.ron");
    let text = std::fs::read_to_string(&def).unwrap();
    let timed = text.replace(
        "settings: { \"grow_time\": 1.0 }",
        &format!("settings: {{ \"grow_time\": {grow_time:?} }}"),
    );
    assert!(
        text.contains("\"grow_time\": 1.0"),
        "the definition sets grow_time"
    );
    std::fs::write(&def, timed).unwrap();
    let mut crops = Session::open(&dir, &[]);
    crops
        .build()
        .unwrap_or_else(|e| panic!("the crops compile: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(
        &pack,
        PACK,
        &[&format!(
            "\"manifold-item:container\": (layout: \"{POUCH}\")"
        )],
        true,
    );
    support::write(&pack, "data/container_layouts/pouch.ron", POUCH_LAYOUT);
    let (server, presser, peer, body, at) = serve(tmp.path());
    Rig {
        crops,
        server,
        presser,
        peer,
        body,
        at,
        tmp,
    }
}

fn serve(tmp: &Path) -> (Server, Presser, u64, (u64, u64), glam::Vec3) {
    let booted = ModTest::at(tmp.join(CROPS))
        .with_dev_mod(tmp.join(PACK))
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Picker",
            PresserOptions {
                latency_ticks: 6,
                predict_movement: false,
            },
        )
        .expect("a player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    let peer = presser.player_id().expect("joined");
    support::watch(&mut server, &mut presser, &mut []);
    presser.take_cues();
    server
        .with_world(|world| {
            use manifold_engine::world::WorldSun;
            world.insert_resource(manifold_engine::sky::fixture::planet());
            if !world.contains_resource::<manifold_engine::sim::TimeScale>() {
                world.insert_resource(manifold_engine::sim::TimeScale::default());
            }
            if !world.contains_resource::<WorldSun>() {
                world.insert_resource(WorldSun::default());
            }
        })
        .unwrap();
    let body = support::body_of(&mut server, peer).expect("the player's body");
    let id = support::durable(&mut server, body);
    let at = support::position(&mut server, body);
    (server, presser, peer, (body, id), at)
}

/// A row of the engine's cost ledger for the mod.
#[derive(Clone, Debug, Default)]
struct Row {
    name: String,
    calls: u64,
    fuel: u64,
    wall_us: u64,
    fuel_max: u64,
}

impl Rig {
    fn step(&mut self, ticks: u32) {
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.presser], ticks)
            .unwrap();
    }

    fn restart_after(self, off: std::time::Duration) -> Rig {
        let Rig {
            crops,
            server,
            presser,
            tmp,
            ..
        } = self;
        drop(presser);
        server.shutdown().unwrap();
        std::thread::sleep(off);
        let (server, presser, peer, body, at) = serve(tmp.path());
        Rig {
            crops,
            server,
            presser,
            peer,
            body,
            at,
            tmp,
        }
    }

    fn rate(&mut self) -> u32 {
        support::tick_rate(&mut self.server)
    }

    /// The cell `d` from the player's feet.
    fn cell(&self, d: [i32; 3]) -> [i32; 3] {
        [
            self.at.x.floor() as i32 + d[0],
            self.at.y.floor() as i32 + d[1],
            self.at.z.floor() as i32 + d[2],
        ]
    }

    /// Midnight (0) or noon (0.5).
    fn time_of_day(&mut self, fraction: f64) {
        self.server
            .with_world(move |world| {
                let clock = world.resource_mut::<manifold_engine::world::WorldClock>();
                clock.days_since_epoch = clock.days_since_epoch.floor() + fraction;
            })
            .unwrap();
        self.step(2);
    }

    /// Write `cells` in one go, as the harness's own block set does (an edit out
    /// of band, which the engine's change log and its block timers see): each a
    /// place, a block, and its stage (none: the type's default value).
    fn write(&mut self, cells: Vec<([i32; 3], &'static str, Option<i64>)>) {
        let last = cells.last().map(|c| (c.0, c.1));
        self.server
            .with_world(move |world| {
                let registry = {
                    let resources = world.resources_ref();
                    Arc::clone(&*resources.get::<Arc<BlockRegistry>>())
                };
                for (p, name, stage) in &cells {
                    let mut value = registry.lookup_by_name(name).expect("a block");
                    if let Some(s) = stage {
                        value = registry
                            .with_prop(value, "stage", &s.to_string())
                            .expect("a stage");
                    }
                    manifold_server_state::apply_dev_input(
                        world,
                        &manifold_server_state::DevInput::SetBlock {
                            space: WorldSpaceId::DEFAULT,
                            pos: BlockPos::new(p[0], p[1], p[2]),
                            block: value.raw(),
                        },
                    );
                }
            })
            .unwrap();
        self.step(2);
        if let Some((pos, name)) = last {
            assert_eq!(
                self.server.block_at(pos).unwrap().as_deref(),
                Some(name),
                "written up to the last cell, {pos:?}"
            );
        }
    }

    /// Blooms at `stage` in a box of `n` cells from `corner`, water every fifth
    /// cell across (and on the bottom layer of a box under 3 high) so that each
    /// bloom has water within 4. Gives how many blooms.
    fn plant(&mut self, corner: [i32; 3], n: [i32; 3], stage: i64) -> usize {
        let mut cells = Vec::new();
        let mut blooms = 0;
        for x in 0..n[0] {
            for y in 0..n[1] {
                for z in 0..n[2] {
                    let pos = [corner[0] + x, corner[1] + y, corner[2] + z];
                    let layer = if n[1] < 3 { y == 0 } else { y % 5 == 2 };
                    if x % 5 == 2 && z % 5 == 2 && layer {
                        cells.push((pos, WATER, None));
                    } else {
                        cells.push((pos, BLOOM, Some(stage)));
                        blooms += 1;
                    }
                }
            }
        }
        self.write(cells);
        blooms
    }

    /// Air over a box of `n` cells from `corner`.
    fn clear(&mut self, corner: [i32; 3], n: [i32; 3]) {
        let mut cells = Vec::new();
        for x in 0..n[0] {
            for y in 0..n[1] {
                for z in 0..n[2] {
                    let pos = [corner[0] + x, corner[1] + y, corner[2] + z];
                    cells.push((pos, manifold_world::block::AIR_NAME, None));
                }
            }
        }
        self.write(cells);
    }

    /// The mod's rows: its entries (each system) or its labels (each run's code).
    fn ledger(&mut self, labels: bool) -> Vec<Row> {
        self.server
            .with_world(move |world| {
                let costs = world.resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>();
                let rows = if labels {
                    costs.labels(Some(CROPS))
                } else {
                    costs.entries(Some(CROPS))
                };
                rows.iter()
                    .map(|r| Row {
                        name: r.name.to_string(),
                        calls: r.stats.calls,
                        fuel: r.stats.fuel,
                        wall_us: r.stats.wall_us,
                        fuel_max: r.stats.fuel_max,
                    })
                    .collect()
            })
            .unwrap()
    }

    fn label(&mut self, holding: &str) -> Row {
        let rows = self.ledger(true);
        rows.into_iter()
            .find(|r| r.name.contains(holding))
            .unwrap_or_default()
    }

    /// The block system's row.
    fn system(&mut self) -> Row {
        let rows = self.ledger(false);
        rows.into_iter()
            .find(|r| r.name.contains("block"))
            .unwrap_or_default()
    }

    /// Let the cost window go by, so what runs next has it to itself.
    fn quiet(&mut self) {
        let w = self
            .server
            .with_world(|world| {
                world
                    .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                    .window()
            })
            .unwrap();
        self.step(w + 1);
    }

    fn print_rows(&mut self) {
        for r in self.ledger(false) {
            eprintln!("entry {:?}: {} calls, {} fuel", r.name, r.calls, r.fuel);
        }
        for r in self.ledger(true) {
            eprintln!("label {:?}: {} calls, {} fuel", r.name, r.calls, r.fuel);
        }
    }

    fn use_block(&mut self, pos: [i32; 3]) {
        let (peer, body) = (self.peer, self.body);
        self.server
            .with_world(move |world| {
                let at = BlockPos::new(pos[0], pos[1], pos[2]);
                let value =
                    manifold_server_state::script_edit::block_at(world, WorldSpaceId::DEFAULT, at)
                        .expect("a block there");
                manifold_server_state::block_events::queue_use(
                    world,
                    WorldSpaceId::DEFAULT,
                    at,
                    value,
                    body,
                    peer,
                )
            })
            .unwrap();
    }

    fn stage(&mut self, pos: [i32; 3]) -> Option<i64> {
        self.server
            .with_world(move |world| {
                let registry = {
                    let resources = world.resources_ref();
                    Arc::clone(&*resources.get::<Arc<BlockRegistry>>())
                };
                let value = manifold_server_state::script_edit::block_at(
                    world,
                    WorldSpaceId::DEFAULT,
                    BlockPos::new(pos[0], pos[1], pos[2]),
                )?;
                registry.prop_text(value, "stage")?.parse().ok()
            })
            .unwrap()
    }

    fn problems(&mut self) -> Vec<String> {
        support::notices(&mut self.server)
    }
}

/// One run's fuel: the label's fuel over its calls.
fn per_run(r: &Row) -> u64 {
    r.fuel / r.calls.max(1)
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn what_each_run_costs() {
    let mut r = rig(1.0);
    let rate = r.rate();
    eprintln!("== rung 11 runs ({}, {rate} ticks a second)", profile());
    const TIMER: &str = "every ~grow_time";

    // Each measure plants its blooms into a window with no runs in it, and
    // reads the runs of the half second after.
    let (corner, size) = (r.cell([2, 0, 2]), [12, 2, 12]);

    // Growing: blooms at stage 0, at night, near water (hardly one has four
    // runs in half a second, so each run is a growth).
    r.time_of_day(0.0);
    r.quiet();
    let n = r.plant(corner, size, 0);
    r.step(rate / 2);
    let grows = r.label(TIMER);
    r.print_rows();
    let all_in = r.system();
    eprintln!(
        "the block system for those runs: {} fuel in {} calls, {} a run all in",
        all_in.fuel,
        all_in.calls,
        all_in.fuel / grows.calls.max(1)
    );
    eprintln!(
        "a growth run that grows: {} fuel ({} runs of {n} blooms, {:.1} us each)",
        per_run(&grows),
        grows.calls,
        grows.wall_us as f64 / grows.calls.max(1) as f64
    );
    assert!(grows.calls > 20, "they ran: {grows:?}");

    // By day: each run returns at `is_night`.
    r.clear(corner, size);
    r.time_of_day(0.5);
    r.quiet();
    r.plant(corner, size, 0);
    r.step(rate / 2);
    let day = r.label(TIMER);
    eprintln!(
        "a growth run that returns by day: {} fuel ({} runs, {:.1} us each)",
        per_run(&day),
        day.calls,
        day.wall_us as f64 / day.calls.max(1) as f64
    );

    // At stage 4, on grass: each run spreads when its draw lands on an empty
    // cell over grass. By day, so a new bloom's first run returns at once; in
    // half a second few new ones run at all. Sixty-four of them, three apart.
    r.clear(corner, size);
    let size = [24, 1, 24];
    let mut grass = Vec::new();
    for x in -2..size[0] + 2 {
        for z in -2..size[2] + 2 {
            grass.push(([corner[0] + x, corner[1] - 1, corner[2] + z], GRASS, None));
        }
    }
    r.write(grass);
    r.quiet();
    let mut grown = Vec::new();
    for x in (1..size[0]).step_by(3) {
        for z in (1..size[2]).step_by(3) {
            let pos = [corner[0] + x, corner[1], corner[2] + z];
            grown.push((pos, BLOOM, Some(4)));
            grown.push(([pos[0] + 1, pos[1], pos[2] + 1], WATER, None));
        }
    }
    let at_4_blooms: Vec<[i32; 3]> = grown.iter().filter(|c| c.1 == BLOOM).map(|c| c.0).collect();
    r.write(grown);
    r.step(rate / 2);
    let at_4 = r.label(TIMER);
    let mut spread = 0;
    for x in -2..size[0] + 2 {
        for z in -2..size[2] + 2 {
            let pos = [corner[0] + x, corner[1], corner[2] + z];
            if r.stage(pos) == Some(0) {
                spread += 1;
            }
        }
    }
    eprintln!(
        "a growth run at stage 4: {} fuel ({} runs of {} blooms, {spread} of them spread; {:.1} us each)",
        per_run(&at_4),
        at_4.calls,
        at_4_blooms.len(),
        at_4.wall_us as f64 / at_4.calls.max(1) as f64
    );
    let grown = at_4_blooms;

    // A use at stage 4: a mint of 2 to 4, a receive, a write.
    r.quiet();
    assert_eq!(r.stage(grown[0]), Some(4));
    r.use_block(grown[0]);
    r.step(4);
    let used = r.label("use");
    eprintln!(
        "a use at stage 4: {} fuel ({} runs, {} us)",
        per_run(&used),
        used.calls,
        used.wall_us
    );
    assert_eq!(used.calls, 1, "one use: {used:?}");
    let problems = r.problems();
    assert!(problems.is_empty(), "{problems:#?}");

    // A catch-up: the server off ten seconds with the world's offline credit set.
    r.server
        .with_world(|world| {
            use manifold_engine::world::{GameRules, RuleScope, RuleValue};
            world
                .resource_mut::<GameRules>()
                .set(
                    RuleScope::World,
                    GameRules::OFFLINE_CREDIT,
                    RuleValue::Int(1),
                )
                .unwrap();
        })
        .unwrap();
    r.step(2);
    let mut r = r.restart_after(std::time::Duration::from_secs(10));
    let caught = r.label("catch_up");
    eprintln!(
        "a catch-up run: {} fuel ({} runs, {:.1} us each)",
        per_run(&caught),
        caught.calls,
        caught.wall_us as f64 / caught.calls.max(1) as f64
    );
    assert!(caught.calls > 0, "they caught up: {caught:?}");

    for ((what, measured), fuel) in RUNS.iter().zip([
        per_run(&grows),
        per_run(&day),
        per_run(&at_4),
        per_run(&used),
        per_run(&caught),
    ]) {
        gated(what, fuel, *measured);
    }
    r.server.shutdown().unwrap();
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn the_growth_tick() {
    // About 100,000: a box 50 by 40 by 52, less its water.
    let sizes: [(usize, [i32; 3]); 3] = [
        (1, [1, 1, 1]),
        (1_000, [10, 10, 10]),
        (100_000, [50, 40, 50]),
    ];
    for (i, (want, n)) in sizes.into_iter().enumerate() {
        let mut r = rig(480.0);
        let rate = r.rate();
        r.time_of_day(0.0);
        let corner = r.cell([3, 0, -n[2] / 2]);
        let planted = if want == 1 {
            r.write(vec![
                (corner, BLOOM, Some(0)),
                ([corner[0] + 1, corner[1], corner[2]], WATER, None),
            ]);
            1
        } else {
            r.plant(corner, n, 0)
        };
        r.quiet();
        // The window: 2,400 ticks, read every cost window.
        let window = 2_400u32;
        let w = r
            .server
            .with_world(|world| {
                world
                    .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                    .window()
            })
            .unwrap();
        let (mut fuel, mut calls, mut worst, mut us) = (0u64, 0u64, 0u64, Vec::new());
        let mut runs = 0u64;
        let mut left = window;
        while left > 0 {
            let step = left.min(w);
            for _ in 0..step {
                let started = std::time::Instant::now();
                r.step(1);
                us.push(started.elapsed().as_secs_f64() * 1e6);
            }
            let s = r.system();
            fuel += s.fuel;
            calls += s.calls;
            worst = worst.max(s.fuel_max);
            runs += r.label("every ~grow_time").calls;
            left -= step;
        }
        let mean_us = us.iter().sum::<f64>() / us.len() as f64;
        let worst_us = us.iter().copied().fold(0.0, f64::max);
        let per_tick = fuel / u64::from(window);
        eprintln!(
            "growth tick, {planted} blooms ({}): {per_tick} fuel a tick in the mean, {worst} at worst; \
             {calls} system calls and {runs} runs over {window} ticks, {} fuel a run all in; a tick \
             {mean_us:.0} us in the mean, {worst_us:.0} us at worst ({rate} a second)",
            profile(),
            fuel / runs.max(1)
        );
        gated(
            &format!("the growth tick at {want} blooms, fuel a tick"),
            per_tick,
            TICKS[i].1,
        );
        let problems = r.problems();
        assert!(problems.is_empty(), "{problems:#?}");
        r.server.shutdown().unwrap();
    }
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn a_stress_figure() {
    let mut r = rig(5.0);
    r.time_of_day(0.0);
    let corner = r.cell([3, 0, -25]);
    let planted = r.plant(corner, [50, 40, 50], 0);
    r.quiet();
    let window = 600u32;
    let stats = |r: &mut Rig| {
        r.server
            .with_world(|world| {
                world
                    .resource::<manifold_server_state::block_ticks::BlockTicks>()
                    .stats()
            })
            .unwrap()
    };
    let in_flight = |r: &mut Rig| {
        r.server
            .with_world(|world| {
                if world.contains_resource::<manifold_server_state::script_edit::EditDrafts>() {
                    world
                        .resource::<manifold_server_state::script_edit::EditDrafts>()
                        .runs_in_flight()
                } else {
                    0
                }
            })
            .unwrap()
    };
    let before = stats(&mut r);
    let (mut us, mut waiting) = (Vec::new(), 0usize);
    for _ in 0..window {
        let started = std::time::Instant::now();
        r.step(1);
        us.push(started.elapsed().as_secs_f64() * 1e6);
        waiting = waiting.max(in_flight(&mut r));
    }
    let after = stats(&mut r);
    eprintln!(
        "stress, what the engine counted over {window} ticks: {} runs, {} of them late (a tick or \
         more after they were due), {} refused at the edit step, {} batches nobody took; at most \
         {waiting} runs with edits still in flight after a tick",
        after.runs - before.runs,
        after.late_runs - before.late_runs,
        after.refused_runs - before.refused_runs,
        after.dropped_unclaimed - before.dropped_unclaimed,
    );
    let s = r.system();
    let runs = r.label("every ~grow_time");
    let mean_us = us.iter().sum::<f64>() / us.len() as f64;
    let worst_us = us.iter().copied().fold(0.0, f64::max);
    let problems = r.problems();
    eprintln!(
        "stress, {planted} blooms at a 5 s mean ({}): {} runs over {window} ticks ({:.0} a tick), \
         {} fuel a tick in the mean, {} at worst; a tick {mean_us:.0} us in the mean, {worst_us:.0} us \
         at worst; {} problems",
        profile(),
        runs.calls,
        runs.calls as f64 / f64::from(window),
        s.fuel / u64::from(window),
        s.fuel_max,
        problems.len()
    );
    for p in problems.iter().take(5) {
        eprintln!("problem: {p}");
    }
    r.server.shutdown().unwrap();
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn a_chunk_catching_up() {
    let mut r = rig(1.0);
    r.time_of_day(0.5);
    // A box of 10 a side inside one chunk (16 a side), less its water.
    let at = r.cell([0, 0, 0]);
    let corner = [
        at[0].div_euclid(16) * 16 + 16 + 3,
        at[1].div_euclid(16) * 16 + 3,
        at[2].div_euclid(16) * 16 + 3,
    ];
    let planted = r.plant(corner, [10, 10, 10], 0);
    r.server
        .with_world(|world| {
            use manifold_engine::world::{GameRules, RuleScope, RuleValue};
            world
                .resource_mut::<GameRules>()
                .set(
                    RuleScope::World,
                    GameRules::OFFLINE_CREDIT,
                    RuleValue::Int(1),
                )
                .unwrap();
        })
        .unwrap();
    r.step(2);
    let mut r = r.restart_after(std::time::Duration::from_secs(10));
    let caught = r.label("catch_up");
    let system = r.system();
    eprintln!(
        "a chunk catching up, {planted} blooms ({}): {} catch-ups, {} fuel in all ({} each), \
         {} us in all; the block system's worst tick {} fuel",
        profile(),
        caught.calls,
        caught.fuel,
        per_run(&caught),
        caught.wall_us,
        system.fuel_max
    );
    assert!(
        caught.calls as usize >= planted,
        "each bloom caught up: {caught:?}"
    );
    gated("a chunk of 1,000 catching up", caught.fuel, CATCH_UP_1000);
    r.server.shutdown().unwrap();
}
