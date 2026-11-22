//! Rung 11 under load: the nova freezing conveyors of another mod, and a thaw
//! resuming. Printed for the report (`docs/slice-11-report.md`); each run's fuel
//! is gated at what was measured and a tenth. Times mean something only at
//! release, the test binary pinned to the laptop's full-speed cores
//! (`taskset -c 0-3`) and the machine otherwise idle; they are printed, not gated.
//!
//! The mods are `beltworks.rs`'s: the caster `tests/mods/patina-nova` without its
//! own offerer, and `tests/mods/patina-beltworks`, whose conveyor is a block.
//!
//! - `the_nova_freezing_conveyors`: a press with 1 conveyor in range, and one with
//!   50: the fuel of the press's run (the caster's label), and of the conveyors'
//!   `freeze`s, each a call into the conveyor mod (that mod's fuel over the press,
//!   for each conveyor); what a conveyor more costs the caster.
//! - `a_thaw_resuming`: the conveyor's thaw, resumed from its wait on its cell: its
//!   label's fuel across the wait (the label holds the start of the thaw too).
//!
//! Run it one test at a time (`--test-threads 1`).

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, copy_sources, player_pack};

const NOVA_MOD: &str = "patina-nova";
const BELT_MOD: &str = "patina-beltworks";
const PACK: &str = "patina-e2e-blocks";
const NOVA: &str = "patina-nova:nova";
const CONVEYOR: &str = "beltworks:conveyor";
const BELTWORKS: &str = "beltworks";

/// Each figure's fuel as measured at release against engine `bc0cc1761`, each
/// gate a tenth over, rounded down: a press freezing one conveyor, one freezing
/// 50, a conveyor's `freeze` (at 50), and a thaw resuming.
/// Re-set by perf-opt-1 (2026-11-19, engine `d3bc73a70b`, release, pinned): each the
/// lower of its pin and that run's measure, so no gate rose (the compiler's
/// optimiser, integer checks, map index and inlining).
/// Re-set for ladder-on-base (2026-11-22, the orchestrator's call): the press with one
/// conveyor calls base-logic's `Cooldown` twice (`ready_for`, `start_for`), each a call
/// through the host, about 283 fuel at the caller. The nova keeps the write-back of
/// its frames around them, since it offers `Freezable`, base-logic's own trait, which
/// base-logic's code could call back (`specs/cross-mod-call-overhead.md`, candidate 1).
/// Measured on compiler `94cbc9b`, base rebuilt by it (1,554 before).
/// Re-set for base-logic 0.3.0 (perf-opt-1, batch W; the owner's item 683): the
/// conveyor offers the now required `Freezable.thaw`, and its `thaw_in` resumes into
/// `thaw()` (a call, and a check that it is still frozen) as example 09 does: a thaw
/// resuming 516 (442 before). Measured on bulk-21 `ff15deb6ab`, release, pinned.
const MEASURED: [(&str, u64); 4] = [
    ("the nova's press, 1 conveyor", 2_120),
    ("the nova's press, 50 conveyors", 16_548),
    ("a conveyor's freeze", 4_162),
    ("a thaw resuming", 516),
];

fn profile() -> &'static str {
    if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    }
}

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
    server: Server,
    presser: Presser,
    at: glam::Vec3,
    _tmp: tempfile::TempDir,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    // The stand-ins' data and base-logic (the nova's Cooldown, the trait).
    let deps = support::standins_and_base(&["base-logic"]);
    let nova_dir = tmp.path().join(NOVA_MOD);
    copy_sources(NOVA_MOD, &nova_dir);
    std::fs::remove_file(nova_dir.join("scripts/puddle.pta")).unwrap();
    Session::open(&nova_dir, &deps)
        .build()
        .unwrap_or_else(|e| panic!("the nova compiles: {e:#?}"));
    let belt_dir = tmp.path().join(BELT_MOD);
    copy_sources(BELT_MOD, &belt_dir);
    Session::open(&belt_dir, &deps)
        .build()
        .unwrap_or_else(|e| panic!("the conveyor compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(
        &pack,
        PACK,
        &[
            "patina-nova:frost_nova",
            "patina-nova:frost_nova--settings",
            "base:cooldown",
            "base:cooldown--settings",
            "patina-nova:census",
            "patina-nova:census--public",
            "patina-nova:census--settings",
            "patina-nova:bare",
        ],
        true,
    );
    let mut test = ModTest::at(&nova_dir);
    for d in &deps {
        test = test.with_dev_mod(d);
    }
    let booted = test
        .with_dev_mod(&belt_dir)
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
    let mut presser = server
        .join_presser(
            "Caster",
            PresserOptions {
                latency_ticks: 6,
                predict_movement: false,
            },
        )
        .expect("a player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    let player = presser.player_id().expect("joined");
    support::watch(&mut server, &mut presser, &mut []);
    presser.take_cues();
    let body = support::body_of(&mut server, player).expect("the caster's body");
    let at = support::position(&mut server, body);
    Rig {
        server,
        presser,
        at,
        _tmp: tmp,
    }
}

/// A row of the engine's cost ledger.
#[derive(Clone, Debug, Default)]
struct Row {
    name: String,
    calls: u64,
    fuel: u64,
    wall_us: u64,
}

impl Rig {
    fn step(&mut self, ticks: u32) {
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.presser], ticks)
            .unwrap();
    }

    fn press(&mut self, key: &str) {
        self.presser.press(key).unwrap();
        self.presser.idle();
        support::until_answered(&mut self.server, &mut self.presser, &mut []);
        self.step(4);
    }

    /// `n` conveyors around the caster, nearest first, none on their cell.
    fn conveyors(&mut self, n: usize) -> Vec<[i32; 3]> {
        let (x0, y0, z0) = (
            self.at.x.floor() as i32,
            self.at.y.floor() as i32,
            self.at.z.floor() as i32,
        );
        let mut cells = Vec::new();
        for y in [0, 1, -1] {
            for x in -3..=3i32 {
                for z in -3..=3i32 {
                    if x == 0 && z == 0 && y >= 0 {
                        continue;
                    }
                    cells.push([x0 + x, y0 + y, z0 + z]);
                }
            }
        }
        cells.sort_by_key(|c| (c[0] - x0).pow(2) + (c[1] - y0).pow(2) + (c[2] - z0).pow(2));
        cells.truncate(n);
        for c in &cells {
            self.server.set_block(*c, CONVEYOR).unwrap();
        }
        self.step(2);
        cells
    }

    fn ledger(&mut self, module: &'static str) -> Vec<Row> {
        self.rows(module, true)
    }

    /// The module's rows: its labels (each run's code) or its entries (each call
    /// the engine made into it).
    fn rows(&mut self, module: &'static str, labels: bool) -> Vec<Row> {
        self.server
            .with_world(move |world| {
                let costs = world.resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>();
                let rows = if labels {
                    costs.labels(Some(module))
                } else {
                    costs.entries(Some(module))
                };
                rows.iter()
                    .map(|r| Row {
                        name: r.name.to_string(),
                        calls: r.stats.calls,
                        fuel: r.stats.fuel,
                        wall_us: r.stats.wall_us,
                    })
                    .collect()
            })
            .unwrap()
    }

    fn label(&mut self, module: &'static str, holding: &str) -> Row {
        self.ledger(module)
            .into_iter()
            .find(|r| r.name.contains(holding))
            .unwrap_or_default()
    }

    fn print_rows(&mut self) {
        for module in [NOVA_MOD, BELTWORKS] {
            for (kind, labels) in [("entry", false), ("label", true)] {
                for r in self.rows(module, labels) {
                    eprintln!(
                        "{kind} {module} {:?}: {} calls, {} fuel, {} us",
                        r.name, r.calls, r.fuel, r.wall_us
                    );
                }
            }
        }
    }

    fn problems(&mut self) -> Vec<String> {
        support::notices(&mut self.server)
    }
}

/// The press's run, and the conveyor mod's fuel over it (its `freeze`s), with
/// `n` conveyors in range.
fn freezing(n: usize) -> (Row, u64) {
    let mut r = rig();
    let cells = r.conveyors(n);
    assert_eq!(cells.len(), n);
    r.press(NOVA);
    r.print_rows();
    let press = r.label(NOVA_MOD, "press");
    let conveyors: u64 = r.rows(BELTWORKS, false).iter().map(|e| e.fuel).sum();
    let frozen = r.label(BELTWORKS, "thaw_in");
    let problems = r.problems();
    assert!(problems.is_empty(), "{problems:#?}");
    eprintln!(
        "the nova's press with {n} conveyors ({}): {} fuel ({} us); the conveyors' freezes \
         {conveyors} fuel in all, {} each",
        profile(),
        press.fuel,
        press.wall_us,
        conveyors / n as u64
    );
    assert_eq!(press.calls, 1, "one press");
    assert_eq!(
        frozen.calls as usize, n,
        "each conveyor frozen, its thaw started"
    );
    r.server.shutdown().unwrap();
    (press, conveyors / n as u64)
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn the_nova_freezing_conveyors() {
    let (one, _) = freezing(1);
    let (fifty, freeze) = freezing(50);
    let more = (fifty.fuel.saturating_sub(one.fuel)) / 49;
    eprintln!(
        "a conveyor more costs the caster {more} fuel ({})",
        profile()
    );
    gated(MEASURED[0].0, one.fuel, MEASURED[0].1);
    gated(MEASURED[1].0, fifty.fuel, MEASURED[1].1);
    gated(MEASURED[2].0, freeze, MEASURED[2].1);
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn a_thaw_resuming() {
    let mut r = rig();
    r.conveyors(1);
    r.press(NOVA);
    // The thaw's start, in the press's tick.
    let started = r.label(BELTWORKS, "thaw_in");
    // The duration is 5 s; the thaw resumes then.
    let rate = support::tick_rate(&mut r.server);
    r.step(5 * rate + 10);
    r.print_rows();
    let thaw = r.label(BELTWORKS, "thaw_in");
    let resumed = thaw.fuel - started.fuel;
    eprintln!(
        "a thaw resuming ({}): {} fuel ({} runs of the label, {} fuel at its start)",
        profile(),
        resumed,
        thaw.calls,
        started.fuel
    );
    assert_eq!(thaw.calls, started.calls + 1, "it resumed once: {thaw:?}");
    let problems = r.problems();
    assert!(problems.is_empty(), "{problems:#?}");
    gated(MEASURED[3].0, resumed, MEASURED[3].1);
    r.server.shutdown().unwrap();
}
