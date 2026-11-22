//! Rung 9 under load, in a headless Manifold server: T towers and E enemies, what a
//! firing and a tick cost, and what happens at the engine's limits. Printed for the
//! report (`docs/slice-9-report.md`); the figures that are times mean something only
//! at release, the test binary pinned and the machine otherwise idle.
//!
//! The towers are `tower_load_bench.pta`, written into a copy of the towers' mod:
//! the example's tower cut short at each step, each a component of its own. The
//! enemies are the mod's goblin with more health; they stand still, which changes
//! nothing a read costs. Every enemy is in reach of every tower unless a test says.
//!
//! - `what_each_step_of_a_firing_costs`: ten towers that all fire every tick, for
//!   each step of a firing and each number of enemies: fuel and time for a firing.
//! - `the_shipped_schedule`: towers at 2 a second, started where their timers'
//!   seeded points put them: what a tick costs in the mean and at its worst, and how
//!   many fire on one tick.
//! - `where_the_shipped_schedule_meets_the_limits`: more and more towers at 2 a
//!   second, until a tick has more firing on it than the engine answers: the count
//!   at which a creator's towers first meet the row limit and the query limit.
//!
//! Run it one test at a time (`--test-threads 1`): each times its own ticks.
//!
//! - `a_hundred_towers_on_one_tick`: a hundred towers made to fire on the same tick,
//!   against the engine's 64 region queries and 16,384 rows a mod a tick. The
//!   timers stop at the limit and the rest fire on the next tick: nothing fails
//!   and no creator is told anything. It pins one thing the engine does today:
//!   past the row limit a list is cut short with no error.
//!
//! A timer is the engine's own entity timer (from engine `be7276d08`): the mod's
//! timer system (`patina_timers`) runs the due ones, and each timer has a row in
//! the engine's cost ledger (`timer <name> (line <n>)`). Before that a timer was a
//! paused call the task system resumed, and these tests read that system's row.

mod support;

use manifold_engine::dyn_value::DynScalar;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, ints, player_pack, repo};

const MOD: &str = "patina-towers";
const PACK: &str = "patina-towers-pack";
const BELT: &str = "patina-belt";
const BENCH: &str = include_str!("tower_load_bench.pta");

/// The engine's limits a mod's finding meets (`manifold-ai`'s `api::entity`).
const QUERIES_A_TICK: usize = 64;
const ROWS_A_TICK: i64 = 16_384;
/// The default fuel a mod has for a tick, and a tick's length at 40 a second.
const TICK_FUEL: f64 = 100_000_000.0;
const TICK_US: f64 = 25_000.0;

fn profile() -> &'static str {
    if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    }
}

/// A bench tower: its archetype's name in the pack, its component's key, and
/// whether its settings are the bench's (`rate` second) or the example tower's.
#[derive(Clone, Copy)]
struct Kind {
    name: &'static str,
    component: &'static str,
    what: &'static str,
}

const TIMER: Kind = Kind {
    name: "bench_timer",
    component: "bench_timer",
    what: "the timer alone",
};
const FIND: Kind = Kind {
    name: "bench_find",
    component: "bench_find",
    what: "+ finding, counted",
};
const FIRST: Kind = Kind {
    name: "bench_first",
    component: "bench_first",
    what: "+ the pick: furthest along its path",
};
const NEAREST: Kind = Kind {
    name: "bench_nearest",
    component: "bench_nearest",
    what: "+ the pick: the nearest",
};
const STRONGEST: Kind = Kind {
    name: "bench_strongest",
    component: "bench_strongest",
    what: "+ the pick: the most health",
};
const SHOOT: Kind = Kind {
    name: "bench_shoot",
    component: "bench_shoot",
    what: "the nearest, hurt, and the sound",
};
const SPLASH: Kind = Kind {
    name: "bench_splash",
    component: "bench_splash",
    what: "everything in range hurt",
};
const ACROSS: Kind = Kind {
    name: "bench_across",
    component: "bench_across",
    what: "everything in range, across mods",
};
const RANGE: Kind = Kind {
    name: "bench_range",
    component: "bench_range",
    what: "a range loop of 100 turns",
};
const SPAWN: Kind = Kind {
    name: "bench_spawn",
    component: "bench_spawn",
    what: "a spawn",
};
const VOLLEY: Kind = Kind {
    name: "bench_volley",
    component: "bench_volley",
    what: "finding, when told to",
};
/// The example's own tower, taking nothing away.
const TOWER: Kind = Kind {
    name: "bench_tower",
    component: "tower",
    what: "the example's tower (aim: first)",
};
const KINDS: [Kind; 12] = [
    TIMER, FIND, FIRST, NEAREST, STRONGEST, SHOOT, SPLASH, ACROSS, RANGE, SPAWN, VOLLEY, TOWER,
];

/// The volley's tower: [`FIND`], which finds only when its `live` setting says. It
/// lets a hundred timers run every tick without a query, then all find on one.
const VOLLEY_SCRIPT: &str = "
component BenchVolley {
    let range = 60m
    let rate = 2/s
    let live = false
    sync var runs = 0
    sync var seen = -1

    on every 1 / rate {
        if live {
            let foes = entity.nearby(Enemy, within: range)
            seen = foes.count
            runs += 1
        }
    }
}
";

struct Rig {
    server: Server,
    #[allow(dead_code)]
    ada: Client,
    at: glam::Vec3,
    _tmp: tempfile::TempDir,
}

/// The towers' mod with the bench towers in it, the belt beside it, and a
/// session with one player. Every bench tower's timer runs `rate` times a second.
fn rig(rate: f64) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    // The base packs the towers build on (base-vitals' Health, base-logic's Button and
    // the trait the bench's tower and the belt name, base-items' CoinPurse) and
    // base-player's title style, with the stand-ins' data (ladder-on-base).
    let deps =
        support::standins_and_base(&["base-player", "base-vitals", "base-logic", "base-items"]);
    let content = repo().join("tests/mods/test-patina");
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    std::fs::write(
        dir.join("scripts/bench.pta"),
        format!("{BENCH}{VOLLEY_SCRIPT}"),
    )
    .unwrap();
    let with: Vec<std::path::PathBuf> = std::iter::once(content.clone())
        .chain(deps.iter().cloned())
        .collect();
    Session::open(&dir, &with)
        .build()
        .unwrap_or_else(|e| panic!("the towers and the bench compile: {e:#?}"));
    let belt = tmp.path().join(BELT);
    copy_sources(BELT, &belt);
    Session::open(&belt, &deps)
        .build()
        .unwrap_or_else(|e| panic!("the belt compiles: {e:#?}"));

    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[], true);
    // Its sturdy enemy carries base-vitals' Health.
    support::players_on_base(&pack, &["base-vitals"]);
    for kind in KINDS {
        let (public, settings) = if kind.component == "tower" {
            (
                String::new(),
                format!("range: 60.0, damage: 0.0, fire_rate: {rate:?}"),
            )
        } else {
            (
                format!("\n        \"{MOD}:{}--public\": (),", kind.component),
                format!("rate: {rate:?}"),
            )
        };
        support::write(
            &pack,
            &format!("data/archetypes/{}.ron", kind.name),
            &format!(
                r#"Archetype(id: "{PACK}:{}", persistence: Session,
    components: {{
        "manifold-sim:position": (),
        "{MOD}:{c}": (),{public}
        "{MOD}:{c}--settings": ({settings}),
    }})
"#,
                kind.name,
                c = kind.component,
            ),
        );
    }
    // An enemy that stands and lasts, and a crate of the belt's.
    support::write(
        &pack,
        "data/archetypes/sturdy.ron",
        &format!(
            r#"Archetype(id: "{PACK}:sturdy", persistence: Session,
    spatial_layers: ["{MOD}:creature"],
    components: {{
        "manifold-sim:position": (), "manifold-sim:velocity": (), "manifold-sim:yaw": (),
        "manifold-sim:pitch": (), "manifold-sim:motion-mode": (),
        "manifold-nav:locomotion": (profile: "{MOD}:walker"),
        "manifold-nav:path-follower": (speed: 3.0),
        "{MOD}:enemy": (),
        "{MOD}:enemy--settings": (),
        "manifold-gameplay:stats": (base: {{ "base:max_health": 1000000.0 }}),
        "manifold-gameplay:damage-receiver": (resource: "base:health",
            death: (corpse: Linger(ticks: 400), despawn: AfterCorpse)),
        "base:health": (current: 1000000.0),
        "base:health--settings": (max: 1000000.0),
    }})
"#
        ),
    );
    support::write(
        &pack,
        "data/archetypes/crate.ron",
        &format!(
            r#"Archetype(id: "{PACK}:crate", persistence: Session,
    components: {{
        "manifold-sim:position": (),
        "{BELT}:crate": (),
        "{BELT}:crate--public": (),
    }})
"#
        ),
    );
    let mut test = ModTest::at(&dir).with_dev_mod(&content);
    for d in &deps {
        test = test.with_dev_mod(d);
    }
    let booted = test
        .with_dev_mod(&belt)
        .with_dev_mod(&pack)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|player| support::body_of(&mut server, player));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    server.step(40).unwrap();
    let at = support::position(&mut server, body.expect("ada's body"));
    Rig {
        server,
        ada,
        at,
        _tmp: tmp,
    }
}

impl Rig {
    /// `n` of the pack's `name` in a block of rows, `across` to a row and `apart`
    /// metres between, its corner `x` metres to the player's side and 4 ahead.
    fn block(&mut self, name: &str, n: usize, across: usize, apart: f32, x: f32) -> Vec<u64> {
        (0..n)
            .map(|i| {
                let at = self.at
                    + glam::Vec3::new(
                        x + (i % across) as f32 * apart,
                        0.0,
                        4.0 + (i / across) as f32 * apart,
                    );
                support::spawn(&mut self.server, &format!("{PACK}:{name}"), at)
            })
            .collect()
    }

    /// `near` enemies in reach of the towers, and `far` out of it.
    fn enemies(&mut self, near: usize, far: usize) {
        self.block("sturdy", near, 32, 0.5, 4.0);
        self.block("sturdy", far, 32, 0.5, 300.0);
    }

    /// `n` towers, close together, so that many are all as near the enemies.
    fn towers(&mut self, kind: Kind, n: usize) -> Vec<u64> {
        self.block(kind.name, n, 40, 0.25, -14.0)
    }

    /// A bench tower's synced numbers: its runs first.
    fn held(&mut self, kind: Kind, tower: u64) -> Vec<i64> {
        ints(&support::part(
            &mut self.server,
            tower,
            &format!("{MOD}:{}--public", kind.component),
        ))
    }

    /// How many runs every one of `towers` has made, in all.
    fn runs(&mut self, kind: Kind, towers: &[u64]) -> i64 {
        towers.iter().map(|t| self.held(kind, *t)[0]).sum()
    }

    fn no_problems(&mut self) {
        assert!(
            support::problems(&mut self.server).is_empty(),
            "{:#?}",
            support::notices(&mut self.server)
        );
    }
}

/// A row of the engine's cost ledger (`/scripts cost`) for the mod.
#[derive(Clone, Debug)]
struct Row {
    name: String,
    calls: u64,
    fuel: u64,
    wall_us: u64,
    fuel_max: u64,
}

/// The mod's rows: its entries (each system) or its labels (each function run).
fn ledger(server: &mut Server, labels: bool) -> Vec<Row> {
    server
        .with_world(move |world| {
            let costs = world.resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>();
            let rows = if labels {
                costs.labels(Some(MOD))
            } else {
                costs.entries(Some(MOD))
            };
            rows.iter()
                .map(|r| Row {
                    name: r.name.to_string(),
                    calls: r.stats.calls,
                    fuel: r.stats.fuel,
                    wall_us: r.stats.wall_us,
                    fuel_max: r.stats.fuel_max,
                })
                .collect::<Vec<_>>()
        })
        .unwrap()
}

/// The mod's timer system's row: every timer's run is in it.
fn timers_row(server: &mut Server) -> Row {
    ledger(server, false)
        .into_iter()
        .find(|r| r.name.contains("patina_timers"))
        .unwrap_or(Row {
            name: "patina_timers".into(),
            calls: 0,
            fuel: 0,
            wall_us: 0,
            fuel_max: 0,
        })
}

/// Each of `ticks` ticks' wall time, in microseconds.
fn timed(server: &mut Server, ticks: u32) -> Vec<f64> {
    (0..ticks)
        .map(|_| {
            let started = std::time::Instant::now();
            server.step(1).unwrap();
            started.elapsed().as_secs_f64() * 1e6
        })
        .collect()
}

fn mean(of: &[f64]) -> f64 {
    of.iter().sum::<f64>() / of.len().max(1) as f64
}

fn worst(of: &[f64]) -> f64 {
    of.iter().copied().fold(0.0, f64::max)
}

/// What one firing of `kind` costs with `near` things in reach: ten towers that
/// fire every tick, measured over `ticks` ticks. The fuel and the engine's own time
/// are the timer system's, in all, for each run; the tick's time is what a tick with
/// the towers takes over the same world without them, for each tower.
struct Firing {
    fuel: f64,
    /// Of the fuel, what the engine's ledger charges the timer itself (its row):
    /// the rest is the timer system around its timers, which asks what is due
    /// once a run.
    own_fuel: f64,
    engine_us: f64,
    tick_us: f64,
    /// Each window's `engine_us`, of which `engine_us` is the median (ENG-363).
    windows: Vec<f64>,
}

fn firing(kind: Kind, near: usize, ticks: u32) -> Firing {
    firing_of(kind, near, ticks, 10)
}

/// [`firing`], with `count` towers: [`support::WINDOWS`] windows, each on a rig of its
/// own, and each figure the median of the windows' (ENG-363). The engine's cost
/// ledger keeps a rolling 600 ticks and has no reset, so windows back to back in one
/// rig would reach past it; a rig a window keeps each window's span as one window's
/// was. The fuel is the same in every window.
fn firing_of(kind: Kind, near: usize, ticks: u32, count: usize) -> Firing {
    let each: Vec<Firing> = (0..support::WINDOWS)
        .map(|_| firing_window(kind, near, ticks, count))
        .collect();
    let median =
        |of: fn(&Firing) -> f64| support::median_of(&each.iter().map(of).collect::<Vec<_>>());
    Firing {
        fuel: median(|f| f.fuel),
        own_fuel: median(|f| f.own_fuel),
        engine_us: median(|f| f.engine_us),
        tick_us: median(|f| f.tick_us),
        windows: each.iter().map(|f| f.engine_us).collect(),
    }
}

/// One window of [`firing_of`]: a rig of its own, `count` towers firing over `ticks`
/// ticks.
fn firing_window(kind: Kind, near: usize, ticks: u32, count: usize) -> Firing {
    let mut r = rig(40.0);
    if kind.name == ACROSS.name {
        r.block("crate", near, 32, 0.5, 4.0);
    } else {
        r.enemies(near, 0);
    }
    r.server.step(40).unwrap();
    let without = mean(&timed(&mut r.server, ticks));
    let towers = r.towers(kind, count);
    r.server.step(20).unwrap();
    let (runs, row) = (r.runs(kind, &towers), timers_row(&mut r.server));
    let with = mean(&timed(&mut r.server, ticks));
    let (runs, now) = (r.runs(kind, &towers) - runs, timers_row(&mut r.server));
    r.no_problems();
    assert!(
        now.calls > row.calls,
        "the timer system has a row in the ledger: {:#?}",
        ledger(&mut r.server, false)
    );
    assert_eq!(
        runs,
        i64::from(ticks) * count as i64,
        "every tower ran every tick"
    );
    if kind.name == SPAWN.name {
        // (Markers pile up where the towers stand; nothing reads them.)
    } else if let Some(seen) = r.held(kind, towers[0]).get(1).copied()
        && ![TIMER.name, RANGE.name].contains(&kind.name)
    {
        assert_eq!(seen, near as i64, "all {near} in reach were found");
    }
    // The timer's row in the ledger is `timer <Component>.every … (line n)`.
    let component: String = kind
        .component
        .split('_')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect::<String>())
                .unwrap_or_default()
        })
        .collect();
    let own_fuel = ledger(&mut r.server, true)
        .into_iter()
        .find(|l| l.name.starts_with(&format!("timer {component}.every")))
        .map_or(0.0, |l| l.fuel as f64 / l.calls.max(1) as f64);
    r.server.shutdown().unwrap();
    Firing {
        own_fuel,
        fuel: (now.fuel - row.fuel) as f64 / runs as f64,
        engine_us: (now.wall_us - row.wall_us) as f64 / runs as f64,
        tick_us: (with - without) / count as f64,
        windows: Vec::new(),
    }
}

/// What was measured at release, pinned, the lease held alone, on engine
/// `75311fda6` (2026-11-15), with timers the engine's own: a kind of tower, how many
/// in reach, and one firing's fuel and time by the engine's ledger. Each is held to
/// these with a tenth of slack (the orchestrator's rule, as rung 8's costs are
/// held); the times at release only, and with three microseconds more, which is
/// what two runs of the same figure differ by.
///
/// (When a timer was a paused call, on engine `5936417bc`, the same rows were: the
/// timer alone 4,161 fuel and 5.5 us; finding 6,609 and 14.2; first 16,982 and 25.2;
/// nearest 6,810 and 14.3; strongest 57,882 and 64.9; a whole tower 7,892 and 16.6;
/// a splash 90,919 and 67.1. With 1,000 in reach: 4,225 and 7.7; 22,873 and 81.4;
/// 125,046 and 190.2; 23,074 and 80.1; 534,046 and 634.9; 24,156 and 83.9; 865,883
/// and 685.6. Across mods 6,697, 227,847 and 2,269,309; a spawn 5,698; a range
/// 8,092.)
///
/// These figures were measured unpinned (rung 9). Rung 11 re-set `bench_across`'s
/// times, not its fuel: the search moved to `offering-near` (rung 11 E7), which
/// builds a found thing per entity (handle, position, distance, offer, lasting):
/// +0.2 us an entity; measured pinned to Zen 5 CPUs 0-3, three runs, 2026-11-16.
/// They were 9.1, 233.8 and 2,365.3 us; each is now the highest of the three runs.
/// The fuel, 3,357, 185,867 and 1,877,552 on the new path, is within its tenth.
/// Re-set by perf-opt-1 (2026-11-19, engine `d3bc73a70b`, release, pinned): each the
/// lower of its pin and that run's measure, so no gate rose (the compiler's
/// optimiser, integer checks, map index and inlining).
///
/// Re-set for code placement (2026-11-19, the owner's rule: a time that moves only
/// with where the release build places code is re-gated): the find's three times
/// at 1,000 in reach, `bench_find`, `bench_nearest` and `bench_shoot`, were 79.8,
/// 79.7 and 82.5 us; each is now the highest of three runs on engine `0597df60a2`
/// (laptop, release, CPUs 0-3, the lease held alone), fuel unchanged. The probe:
/// engine `42525c6d6d` measured 81.0, 81.5 and 84.4, and the same engine with one
/// unused field added to `ComponentMeta`, never read, 93.9, 94.6 and 98.4. The engine
/// change that moved them (`ComponentMeta::write_check`, D67a's write check following
/// a live reload) adds to a firing one lookup of its write check, 29 ns.
///
/// Re-set for code placement (2026-11-21, the owner's rule, as above): the timer alone
/// at 1,000 in reach was 5.8 us, which the re-set above missed. It ran 6.6-6.9 us until
/// batch C's first verify (2026-11-20 00:19) and 7.5-9.2 us from its second (01:27) on,
/// on every engine since, at 892 fuel throughout: the same placement shift. editor-r16's
/// A/B (six pinned runs an engine): bulk-14 8.38 +/- 0.53, bulk-16 8.97 +/- 0.67, bulk-17
/// 8.69 +/- 0.49 us, fuel 892 on every run, samply profiles level, so no regression. Now
/// the highest of three runs on bulk-17 `9d6c963cf2` (laptop, release, CPUs 0-3, the
/// lease held alone, on mains): 9.1, 8.0 and 9.2 us, fuel unchanged. The engine's
/// settings-check fix (about 17% less system time, a later bulk) re-pins it lower.
///
/// Re-set for ladder-on-base (2026-11-22, the orchestrator's call): the most-health pick
/// and the splash, at 100 and 1,000 in reach. The enemies' Health is base-vitals' now,
/// and each candidate is a call through the host into it. The pick reads `current` once
/// per candidate, about 220 fuel more at the caller; the splash hurts each, about 280
/// more than the stand-in's own Health. That is the inherent cost of a call across mods
/// today, after the redundant write-back around it was cut (`772c7ff`, about 1,000 a
/// call); cutting it further is `specs/cross-mod-call-overhead.md`'s. Measured on
/// compiler `94cbc9b` with base rebuilt by it (its `hurt` skips damage <= 0), slice
/// `30485c3c28`: fuel deterministic, the times at release codegen, CPUs 0-3, the lease
/// held alone (54,219 / 62.2, 87,252 / 65.7, 526,719 / 629.7 and 858,552 / 646.3
/// before).
///
/// Since ENG-363 (gates/median-windows) each time is held by the median of
/// [`support::WINDOWS`] windows, each a rig of its own measured as one window was
/// ([`firing_of`]), and a row prints its windows: a disrupted window can't fail a row
/// that its other windows hold, and a regression moves all of them.
const PINNED: &[(&str, usize, f64, f64)] = &[
    ("bench_timer", 100, 892.0, 4.0),
    ("bench_find", 100, 3324.0, 13.0),
    ("bench_first", 100, 13311.0, 24.1),
    ("bench_nearest", 100, 3503.0, 13.1),
    ("bench_strongest", 100, 76209.0, 155.4),
    ("bench_shoot", 100, 4643.0, 15.0),
    ("bench_splash", 100, 114843.0, 178.1),
    ("bench_timer", 1000, 892.0, 9.2),
    ("bench_find", 1000, 19524.0, 96.3),
    ("bench_first", 1000, 117711.0, 194.0),
    ("bench_nearest", 1000, 19703.0, 96.2),
    ("bench_strongest", 1000, 746709.0, 1520.9),
    ("bench_shoot", 1000, 20843.0, 99.7),
    ("bench_splash", 1000, 1189543.0, 1747.0),
    ("bench_across", 1, 3277.0, 10.0),
    ("bench_across", 100, 181827.0, 253.1),
    ("bench_across", 1000, 1837512.0, 2565.8),
    ("bench_spawn", 0, 2569.0, 8.2),
    ("bench_range", 0, 4904.0, 3.9),
];

/// One tower alone, whose timer system's run is all its own to pay for: the fuel
/// of a firing with an empty body, as measured with [`PINNED`].
/// Re-set by perf-opt-1 (2026-11-19, engine `d3bc73a70b`, release, pinned): each the
/// lower of its pin and that run's measure, so no gate rose (the compiler's
/// optimiser, integer checks, map index and inlining).
const ALONE: f64 = 1218.0;

/// Hold a firing to what was pinned for it.
fn held_to_its_pin(kind: Kind, near: usize, f: &Firing) {
    let Some((_, _, fuel, us)) = PINNED
        .iter()
        .find(|(name, n, ..)| *name == kind.name && *n == near)
    else {
        return;
    };
    assert!(
        f.fuel <= fuel * 1.1,
        "{} with {near} in reach: {:.0} fuel is over the {fuel:.0} pinned by more than a tenth",
        kind.what,
        f.fuel
    );
    if !cfg!(debug_assertions) {
        assert!(
            f.engine_us <= us * 1.1 + 3.0,
            "{} with {near} in reach: {:.1} us (the median of its windows {}) is over the {us:.1} pinned by more than a tenth and 3 us",
            kind.what,
            f.engine_us,
            support::spread(&f.windows, 1)
        );
    }
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn what_each_step_of_a_firing_costs() {
    let (sizes, ticks): (&[usize], u32) = if cfg!(debug_assertions) {
        (&[100], 60)
    } else {
        (&[100, 1000], 200)
    };
    let p = profile();
    eprintln!("== rung 9: one firing, by its steps (ten towers, all firing every tick) ==");
    let mut table: Vec<(Kind, usize, Firing)> = Vec::new();
    for &near in sizes {
        // (The example's own tower has no count of its runs to read: it is in the
        // shipped schedule's test.)
        for kind in [TIMER, FIND, FIRST, NEAREST, STRONGEST, SHOOT, SPLASH] {
            let f = firing(kind, near, ticks);
            eprintln!(
                "[{p}] {near} in reach, {}: {:.0} fuel ({:.0} of it in the timer's own row), {:.1} us by the engine's ledger (windows {}), {:.1} us of the tick",
                kind.what,
                f.fuel,
                f.own_fuel,
                f.engine_us,
                support::spread(&f.windows, 1),
                f.tick_us
            );
            held_to_its_pin(kind, near, &f);
            table.push((kind, near, f));
        }
    }
    // One tower alone: the timer system's run is all its own to pay for.
    let alone = firing_of(TIMER, sizes[0], ticks, 1);
    eprintln!(
        "[{p}] one tower alone, {}: {:.0} fuel a firing ({:.0} of it in the timer's own row), {:.1} us by the engine's ledger (windows {})",
        TIMER.what,
        alone.fuel,
        alone.own_fuel,
        alone.engine_us,
        support::spread(&alone.windows, 1)
    );
    assert!(
        alone.fuel <= ALONE * 1.1,
        "one tower alone: {:.0} fuel a firing is over the {ALONE:.0} pinned by more than a tenth",
        alone.fuel
    );
    // Across mods: one thing in reach is one call; N are N.
    for near in [1, 100]
        .into_iter()
        .chain(sizes.iter().copied().filter(|n| *n > 100))
    {
        let f = firing(ACROSS, near, ticks);
        eprintln!(
            "[{p}] {near} of another mod's in reach, {}: {:.0} fuel, {:.1} us by the engine's ledger (windows {}), {:.1} us of the tick",
            ACROSS.what,
            f.fuel,
            f.engine_us,
            support::spread(&f.windows, 1),
            f.tick_us
        );
        held_to_its_pin(ACROSS, near, &f);
        table.push((ACROSS, near, f));
    }
    // What needs no enemy.
    // (A mod may have 512 things of its own making alive: the spawn's towers make
    // 400 markers.)
    for (kind, ticks) in [(RANGE, ticks.min(40)), (SPAWN, 20)] {
        let f = firing(kind, 0, ticks);
        eprintln!(
            "[{p}] {}: {:.0} fuel ({:.0} of it in the timer's own row), {:.1} us by the engine's ledger (windows {})",
            kind.what,
            f.fuel,
            f.own_fuel,
            f.engine_us,
            support::spread(&f.windows, 1)
        );
        held_to_its_pin(kind, 0, &f);
        table.push((kind, 0, f));
    }
    // The split: each step less the one before it.
    let of = |kind: Kind, near: usize| {
        table
            .iter()
            .find(|(k, n, _)| k.name == kind.name && *n == near)
            .map(|(_, _, f)| (f.fuel, f.engine_us))
            .expect("measured")
    };
    for &near in sizes {
        let (timer, find, shoot, splash) = (
            of(TIMER, near),
            of(FIND, near),
            of(SHOOT, near),
            of(SPLASH, near),
        );
        eprintln!("[{p}] the split with {near} in reach (fuel, us):");
        eprintln!("[{p}]   the timer: {:.0}, {:.1}", timer.0, timer.1);
        eprintln!(
            "[{p}]   finding: {:.0}, {:.1}",
            find.0 - timer.0,
            find.1 - timer.1
        );
        for kind in [FIRST, NEAREST, STRONGEST] {
            let pick = of(kind, near);
            eprintln!(
                "[{p}]   {}: {:.0}, {:.1}",
                kind.what,
                pick.0 - find.0,
                pick.1 - find.1
            );
        }
        let nearest = of(NEAREST, near);
        eprintln!(
            "[{p}]   the call and the sound: {:.0}, {:.1}",
            shoot.0 - nearest.0,
            shoot.1 - nearest.1
        );
        eprintln!(
            "[{p}]   a call onto each of {near}, each: {:.0}, {:.2}",
            (splash.0 - find.0) / near as f64,
            (splash.1 - find.1) / near as f64
        );
    }
    let (timer, range) = (of(TIMER, sizes[0]), of(RANGE, 0));
    eprintln!(
        "[{p}] a turn of a range loop: {:.1} fuel",
        (range.0 - timer.0) / 100.0
    );
    eprintln!(
        "[{p}] a spawn: {:.0} fuel, {:.1} us",
        of(SPAWN, 0).0 - timer.0,
        of(SPAWN, 0).1 - timer.1
    );
}

/// The shipped schedule as measured with [`PINNED`]: towers, in reach, out of
/// reach, the kind, and the mod's fuel a tick in the mean. Held with a tenth of
/// slack. (When a timer was a paused call, in the same order: 8,852; 4,042; 62,907;
/// 12,174; 87,653; 39,548; 627,690; 120,585; 87,690; 39,585.)
const SHIPPED: &[(usize, usize, usize, &str, f64)] = &[
    (10, 100, 0, "bench_tower", 7237.0),
    (10, 100, 0, "bench_shoot", 2435.0),
    (10, 1000, 0, "bench_tower", 61273.0),
    (10, 1000, 0, "bench_shoot", 10535.0),
    (100, 100, 0, "bench_tower", 71462.0),
    (100, 100, 0, "bench_shoot", 23087.0),
    (100, 1000, 0, "bench_tower", 611462.0),
    (100, 1000, 0, "bench_shoot", 104069.0),
    (100, 100, 900, "bench_tower", 71462.0),
    (100, 100, 900, "bench_shoot", 23069.0),
];

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn the_shipped_schedule() {
    let p = profile();
    // (towers, enemies in reach, enemies out of it)
    let cells: &[(usize, usize, usize)] = if cfg!(debug_assertions) {
        &[(10, 100, 0)]
    } else {
        &[
            (10, 100, 0),
            (10, 1000, 0),
            (100, 100, 0),
            (100, 1000, 0),
            (100, 100, 900),
        ]
    };
    let ticks = if cfg!(debug_assertions) { 80 } else { 400 };
    eprintln!("== rung 9: the shipped schedule (2 a second, seeded starts), {ticks} ticks ==");
    for &(towers, near, far) in cells {
        // The example's tower, and the bench's that counts its runs: the same
        // firing but for the pick (first along the path; the nearest).
        for kind in [TOWER, SHOOT] {
            let mut r = rig(2.0);
            r.enemies(near, far);
            r.server.step(40).unwrap();
            let without = timed(&mut r.server, ticks);
            let placed = r.towers(kind, towers);
            r.server.step(40).unwrap();
            let row = timers_row(&mut r.server);
            // Each tick: its time, and how many towers ran on it (where they count).
            let mut us = Vec::new();
            let mut on_a_tick: Vec<i64> = Vec::new();
            let mut last = if kind.component == "tower" {
                0
            } else {
                r.runs(kind, &placed)
            };
            for _ in 0..ticks {
                us.extend(timed(&mut r.server, 1));
                if kind.component != "tower" {
                    let now = r.runs(kind, &placed);
                    on_a_tick.push(now - last);
                    last = now;
                }
            }
            let now = timers_row(&mut r.server);
            r.no_problems();
            let runs = (now.calls - row.calls) as f64;
            let fuel = (now.fuel - row.fuel) as f64;
            let most = on_a_tick.iter().copied().max().unwrap_or(0);
            if let Some((.., pinned)) = SHIPPED
                .iter()
                .find(|(t, n, f, name, _)| (*t, *n, *f, *name) == (towers, near, far, kind.name))
            {
                assert!(
                    fuel / f64::from(ticks) <= pinned * 1.1,
                    "{towers} of {} with {near} in reach: {:.0} fuel a tick is over the {pinned:.0} pinned by more than a tenth",
                    kind.what,
                    fuel / f64::from(ticks)
                );
            }
            eprintln!(
                "[{p}] {towers} of {}, {near} in reach{}: a tick {:.0} us in the mean and {:.0} at its worst ({:.0} and {:.0} without the towers); the mod {:.0} fuel a tick in the mean, {} at its most ({:.3}% of a tick's fuel); the timer system ran on {runs:.0} of {ticks} ticks{}",
                kind.what,
                if far > 0 {
                    format!(" and {far} out of it")
                } else {
                    String::new()
                },
                mean(&us),
                worst(&us),
                mean(&without),
                worst(&without),
                fuel / f64::from(ticks),
                now.fuel_max,
                now.fuel_max as f64 * 100.0 / TICK_FUEL,
                if on_a_tick.is_empty() {
                    String::new()
                } else {
                    format!(
                        "; at most {most} towers fired on one tick ({} on an even spread), so {} region queries and {} rows on that tick, of {QUERIES_A_TICK} and {ROWS_A_TICK}",
                        towers / 20,
                        most,
                        most * near as i64
                    )
                },
            );
            eprintln!(
                "[{p}]   the towers add {:.0} us to the mean tick: {:.2}% of a {TICK_US:.0} us tick",
                mean(&us) - mean(&without),
                (mean(&us) - mean(&without)) * 100.0 / TICK_US
            );
            if !on_a_tick.is_empty() {
                // Every tower fires twice a second, each on its own tick.
                assert_eq!(
                    on_a_tick.iter().sum::<i64>(),
                    (towers as i64) * i64::from(ticks) / 20,
                    "{on_a_tick:?}"
                );
            }
            // The mod's systems and its timers' rows.
            if kind.component != "tower" && towers == 10 && near == 100 {
                for row in ledger(&mut r.server, false) {
                    eprintln!(
                        "[{p}]   the mod's system `{}`: {} runs, {:.0} fuel and {:.2} us a run",
                        row.name,
                        row.calls,
                        row.fuel as f64 / row.calls.max(1) as f64,
                        row.wall_us as f64 / row.calls.max(1) as f64
                    );
                }
                for row in ledger(&mut r.server, true) {
                    eprintln!(
                        "[{p}]   the mod's label `{}`: {} runs, {:.0} fuel and {:.2} us a run",
                        row.name,
                        row.calls,
                        row.fuel as f64 / row.calls.max(1) as f64,
                        row.wall_us as f64 / row.calls.max(1) as f64
                    );
                }
            }
            r.server.shutdown().unwrap();
        }
    }
}

/// How many runs have failed: each problem once, and each time the feed says it
/// happened again.
fn failures(server: &mut Server) -> u32 {
    use manifold_wasm_host_core::diagnostics::{FeedRecord, ScriptFeedLog};
    server
        .with_world(|world| {
            let mut times = std::collections::BTreeMap::new();
            for (_, record) in world.resource::<ScriptFeedLog>().since(0) {
                match record {
                    FeedRecord::Problem(p) => {
                        times.entry(p.id).or_insert(1);
                    }
                    FeedRecord::Repeated { problem, count, .. } => {
                        let n = times.entry(problem).or_insert(1);
                        *n = (*n).max(count);
                    }
                    _ => {}
                }
            }
            times.values().sum()
        })
        .unwrap()
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn a_hundred_towers_on_one_tick() {
    const TOWERS: usize = 100;
    let p = profile();
    eprintln!("== rung 9: a hundred towers on one tick ==");
    for near in [100usize, 1000] {
        // A hundred timers that run every tick and find nothing until told.
        let mut r = rig(40.0);
        r.enemies(near, 0);
        r.server.step(20).unwrap();
        let towers = r.towers(VOLLEY, TOWERS);
        r.server.step(20).unwrap();
        r.no_problems();
        assert_eq!(
            support::tasks(&mut r.server, MOD).len(),
            0,
            "a timer is the engine's, and no paused call"
        );
        // Told, all at once, and slowed to 2 a second: they all find on the next
        // tick, and from there every 20 ticks.
        let settings = format!("{MOD}:{}--settings", VOLLEY.component);
        for t in &towers {
            support::set_setting(&mut r.server, *t, &settings, 1, DynScalar::F64(2.0));
            support::set_setting(&mut r.server, *t, &settings, 2, DynScalar::Bool(true));
        }
        // Three volleys. Each tick: which towers ran and what each found, and how
        // many runs failed.
        let mut state: Vec<(i64, i64)> = vec![(0, -1); TOWERS];
        let mut said = 0;
        let mut by_tick: Vec<(u32, Vec<i64>, u32)> = Vec::new();
        for tick in 1..=62u32 {
            r.server.step(1).unwrap();
            let mut found = Vec::new();
            for (i, t) in towers.iter().enumerate() {
                let now = r.held(VOLLEY, *t);
                if now[0] != state[i].0 {
                    found.push(now[1]);
                }
                state[i] = (now[0], now[1]);
            }
            let failed = failures(&mut r.server);
            if !found.is_empty() || failed != said {
                by_tick.push((tick, found, failed - said));
            }
            said = failed;
        }
        let notices = support::notices(&mut r.server);
        eprintln!(
            "[{p}] {TOWERS} towers told to find on one tick, {near} enemies in reach of each:"
        );
        for (tick, found, failed) in &by_tick {
            let whole = found.iter().filter(|n| **n == near as i64).count();
            let short = found
                .iter()
                .filter(|n| **n > 0 && **n < near as i64)
                .collect::<Vec<_>>();
            let none = found.iter().filter(|n| **n == 0).count();
            eprintln!(
                "[{p}]   tick {tick}: {} ran: {whole} found all {near}, {} found fewer {short:?}, {none} found none; {failed} runs failed; {} rows in all",
                found.len(),
                short.len(),
                found.iter().sum::<i64>()
            );
        }
        eprintln!("[{p}]   what a creator is told, once, with a count: {notices:#?}");

        // At one of the tick's limits the timers stop, and the ones not run are
        // due on the next tick: nothing fails, and nobody is told anything. (When a
        // timer was a paused call, the tower past the limit failed with "too much
        // asked this tick", once with a count, and fired an interval late; this
        // test asserted that failure and its words.)
        assert!(notices.is_empty(), "{notices:#?}");
        assert!(by_tick.iter().all(|(_, _, failed)| *failed == 0));
        let (at, first, _) = &by_tick[0];
        assert!(first.iter().sum::<i64>() <= ROWS_A_TICK);
        if near as i64 * QUERIES_A_TICK as i64 > ROWS_A_TICK {
            // The row limit (engine D01/D44, since `291e429fb1`): a find the
            // tick's rows left cannot answer in full is refused `tick-limit`, and
            // the run that met it is due again next tick, with no strike and
            // nobody told. Each tower reads where it stands (a row) and finds
            // `near`, so the towers that fit in a tick's rows fire on each tick in
            // turn, every find whole, until all have fired: at 1,000 in reach, 16
            // a tick for six ticks, then 4. (Before, the tower that met the limit
            // was handed the rows that were left and no error, 367 of the 1,000,
            // and the timers stopped there for the tick.)
            let per_tick = (ROWS_A_TICK / (near as i64 + 1)) as usize;
            let ticks = TOWERS.div_ceil(per_tick);
            assert!(by_tick.len() >= ticks, "{by_tick:?}");
            for (k, (tick, found, _)) in by_tick[..ticks].iter().enumerate() {
                assert_eq!(*tick, at + k as u32, "a tick each in turn: {by_tick:?}");
                assert_eq!(
                    found.len(),
                    per_tick.min(TOWERS - k * per_tick),
                    "as many as fit in a tick's rows: {by_tick:?}"
                );
            }
            assert!(
                by_tick
                    .iter()
                    .all(|(_, found, _)| found.iter().all(|n| *n == near as i64)),
                "nothing is cut short: {by_tick:?}"
            );
        } else {
            // The 64 searches a mod may make in a tick, then the other 36 on the
            // next tick; every find whole.
            assert_eq!(first.len(), QUERIES_A_TICK, "{by_tick:?}");
            let (next_at, next, _) = &by_tick[1];
            assert_eq!(*next_at, at + 1, "{by_tick:?}");
            assert_eq!(next.len(), TOWERS - QUERIES_A_TICK, "{by_tick:?}");
            assert!(
                by_tick
                    .iter()
                    .all(|(_, found, _)| found.iter().all(|n| *n == near as i64)),
                "inside the row limit every find is whole: {by_tick:?}"
            );
        }
        // Every tower fires in every volley, the ones past the limit a tick or a
        // few late.
        let fewest = state.iter().map(|(runs, _)| *runs).min().unwrap_or(0);
        let most = state.iter().map(|(runs, _)| *runs).max().unwrap_or(0);
        eprintln!(
            "[{p}]   three volleys on: the fewest runs of any tower {fewest}, the most {most}"
        );
        assert!(
            fewest >= 3,
            "{:?}",
            state.iter().map(|s| s.0).collect::<Vec<_>>()
        );
        assert_eq!(support::tasks(&mut r.server, MOD).len(), 0);
        r.server.shutdown().unwrap();
    }
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn where_the_shipped_schedule_meets_the_limits() {
    let p = profile();
    // (enemies in reach of every tower, the numbers of towers tried in turn)
    let tries: &[(usize, &[usize])] = if cfg!(debug_assertions) {
        &[(1000, &[100, 400])]
    } else {
        &[
            (1000, &[100, 120, 140, 160, 180, 200, 240, 280, 320, 360]),
            (100, &[500, 600, 700, 800, 900, 1000, 1100, 1200, 1300]),
        ]
    };
    eprintln!("== rung 9: the shipped schedule, more towers until a limit is met ==");
    for &(near, counts) in tries {
        let mut met = None;
        for &towers in counts {
            let mut r = rig(2.0);
            r.enemies(near, 0);
            r.server.step(20).unwrap();
            let placed = r.towers(SHOOT, towers);
            // Three of the towers' intervals from when they are placed: each has
            // fired at its own place in the interval by the end of the second.
            let mut state: Vec<i64> = vec![0; towers];
            let (mut most, mut most_rows) = (0usize, 0i64);
            let mut short_on: Option<(u32, usize, i64)> = None;
            let mut failed_on: Option<(u32, usize)> = None;
            // The first tick whose finds left no room in the tick's rows for
            // another whole find: a tower due then fires on the next tick, its
            // find whole (engine D01/D44; before, it was handed what was left).
            let mut rows_full_on: Option<(u32, usize, i64)> = None;
            // The first tick with as many searches as a mod may make in one: the
            // timers stop there, and the rest fire on the next tick.
            let mut full_on: Option<u32> = None;
            let mut said = 0;
            for tick in 1..=60u32 {
                r.server.step(1).unwrap();
                let (mut fired, mut rows, mut short) = (0usize, 0i64, None);
                for (i, t) in placed.iter().enumerate() {
                    let now = r.held(SHOOT, *t);
                    if now[0] != state[i] {
                        fired += 1;
                        rows += now[1] + 1;
                        if now[1] < near as i64 {
                            short = Some(now[1]);
                        }
                    }
                    state[i] = now[0];
                }
                if fired > most {
                    (most, most_rows) = (fired, rows);
                }
                if fired >= QUERIES_A_TICK && full_on.is_none() {
                    full_on = Some(tick);
                }
                if rows + near as i64 + 1 > ROWS_A_TICK && rows_full_on.is_none() {
                    rows_full_on = Some((tick, fired, rows));
                }
                if let Some(found) = short
                    && short_on.is_none()
                {
                    short_on = Some((tick, fired, found));
                }
                let failed = failures(&mut r.server);
                if failed > said && failed_on.is_none() {
                    failed_on = Some((tick, fired));
                }
                said = failed;
            }
            let notices = support::notices(&mut r.server);
            eprintln!(
                "[{p}] {towers} towers, {near} in reach: at most {most} fired on one tick ({} on an even spread), {most} region queries and {most_rows} rows{}{}{}{}",
                towers / 20,
                match full_on {
                    Some(tick) => format!(
                        "; at tick {tick} the {QUERIES_A_TICK} searches of a tick were made, and the towers left fired on the next"
                    ),
                    None => String::new(),
                },
                match short_on {
                    Some((tick, fired, found)) => format!(
                        "; at tick {tick}, with {fired} firing, one was handed {found} of the {near} and no error"
                    ),
                    None => String::new(),
                },
                match rows_full_on {
                    Some((tick, fired, rows)) => format!(
                        "; at tick {tick} {fired} firing read {rows} of the {ROWS_A_TICK} rows of a tick, no room for another find"
                    ),
                    None => String::new(),
                },
                match failed_on {
                    Some((tick, fired)) => format!(
                        "; at tick {tick}, with {fired} having fired, a run failed: {notices:?}"
                    ),
                    None => String::new(),
                },
            );
            r.server.shutdown().unwrap();
            // A limit met stops the timers for the tick: no run fails, and no find
            // is cut short (engine D01: a search it cannot answer in full is
            // refused, and the run that met it is due again next tick).
            assert!(failed_on.is_none(), "{notices:#?}");
            assert!(short_on.is_none(), "nothing is cut short: {short_on:?}");
            if rows_full_on.is_some() || full_on.is_some() {
                met = Some(towers);
                break;
            }
            assert!(most <= QUERIES_A_TICK && most_rows <= ROWS_A_TICK);
        }
        eprintln!(
            "[{p}] with {near} in reach of each, the shipped schedule first meets a limit at {} towers",
            met.map_or("more than the most tried".to_string(), |n| n.to_string())
        );
        if !cfg!(debug_assertions) {
            assert!(met.is_some(), "a limit is met within the counts tried");
        }
    }
}
