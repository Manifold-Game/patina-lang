//! Rung 13 under load (stage 9): what the questbook costs, in a headless Manifold
//! server (`specs/rung-13.md`, section 4). Fuel is the module's own instructions
//! (the engine's work in a host call is not fuel), deterministic, and gated at what
//! was measured and a tenth, rounded down. Times mean something only at release,
//! the test binary pinned to the laptop's full-speed cores (`taskset -c 0-3`) and
//! the machine held alone; they are printed, not gated.
//!
//! The mod is the questbook's rig (`questbook_rig`), each test with a chapter of
//! its own in place of the example's and the errands.
//!
//! - `each_run`: one run of each kind, read from the engine's cost ledger with the
//!   window to itself: a `happened` run with one open quest of one task that the
//!   pickup doesn't count; the same with two tasks (the difference is one `counts`
//!   call and its guard); five open quests of two tasks, one counting; a pickup
//!   that completes a quest and opens the next (crediting what is held); a claim
//!   of two rewards (items, and coins earned into base-items' purse, a call into
//!   its mod); and a call between mods (the reporter's `realm.report`, against the
//!   same request without it), beside rung 8's call through a trait.
//! - `players_picking_up`: 1, 100 and 1,000 players, each with three open quests
//!   of two tasks, each picking up a drop every 2 s (staggered), one realm, no
//!   parties, over 2,400 ticks: `happened` runs a tick, the mod's fuel over the
//!   window (gated) and a tick, and its wall time a tick (printed). Players stand
//!   on a square grid five metres apart. The 1,000 row runs at release only.
//!
//! Run it one test at a time (`--test-threads 1`), at release, pinned.

mod questbook_rig;
mod support;

use std::collections::BTreeMap;

use manifold_mod_test::Server;
use questbook_rig::*;

/// The load's window, ticks.
const WINDOW: u32 = 2_400;
/// A pickup each every 2 s, at 40 ticks a second.
const EVERY: u32 = 80;

/// Each run's fuel as measured at release against engine `bd77444565` (two runs,
/// the same, but the call between mods: 1,459 and 1,482, since the player's handles
/// go in its bytes as varints, whose length follows the entity ids of the boot);
/// each gate is a tenth over the larger, rounded down.
/// Re-set by perf-opt-1 (2026-11-19, engine `d3bc73a70b`, release, pinned): each the
/// lower of its pin and that run's measure, so no gate rose (the compiler's
/// optimiser, integer checks, map index and inlining).
/// Re-set by perf/cost-items (2026-11-21, engine `cf51a64ea5`, release, pinned): each
/// the lower of its pin and that run's measure, so no gate rose (criterion 4's cost
/// items: the chapter decoded once a revision and kept between runs; the compare eight bytes at a time; the team kind setting's key fetched when read).
/// Re-set by perf/trait-values-in-data (2026-11-21, engine `9d6c963cf2`, release,
/// pinned, the machine alone, no CI): a kept chapter's trait values (each task's and
/// reward's `kind`) decoded with it once a revision, so a call through one neither
/// compares names nor decodes: 2,793 → 2,458; 439 → 104; 12,825 → 8,805; 12,147 →
/// 10,313; 9,975 → 9,544; the call between mods unchanged (1,472).
/// Re-set in batch Q2 (2026-11-21, engine bulk-18 `7a5f8818d7`, release, pinned, the lease
/// alone, no CI), the orchestrator's call: perf-opt-1's lower values as the final head
/// measures them, with batch P's optional `TaskEntry.was` (versioning-1, ~9 fuel a task:
/// the three cells `hear` loads): 2,458 → 2,467; 104 → 113; 8,805 → 8,913; 10,313 →
/// 10,376; the claim and the call between mods as they were (9,544, 1,472).
/// Re-set in batch U (2026-11-22, engine bulk-20 `8fa0dbff2c` + `cdb6e0502a`, release,
/// pinned, the lease alone, no CI), the orchestrator's call, the counts call alone
/// (113 → 142), each part profiled (rung 18's report): +9 is base-quests' `Happened`,
/// whose six cases pass flattened, 24 values to each `counts` where the example's own
/// three-case enum passed 15 (the questbook's PIR, and an A/B on one compiler and
/// engine: 133 with the example's enum, 142 with base's); +20 is the engine's
/// data-text-keys E1/E2 (`a76e8ec978`, words in data keyed as their writer's), and no
/// call costs more: it made the one-task happened run this row subtracts 20 cheaper
/// (2,467 → 2,447) and left the two-task run at 2,580 (batch T's compiler and
/// questbook, the engine bisected at test-fast: 113 on bulk-19 `7dd998da91`, on E19's
/// line `da29828fc2` and on `d6f4042b42`; 133 from `ea8096fc4a`, its merge).
const RUNS: [(&str, u64); 6] = [
    (
        "a happened run, 1 open quest of 1 task, nothing counts",
        2_467,
    ),
    ("a counts call (a Collect) and its guard", 142),
    (
        "a happened run, 5 open quests of 2 tasks, one counts",
        8_913,
    ),
    (
        "a happened run that completes a quest and opens the next",
        10_376,
    ),
    (
        "a claim, two rewards (items, and coins into base-items' purse)",
        9_544,
    ),
    (
        "a call between mods (realm.report), beside a trait call's 2,008",
        1_472,
    ),
];
/// The load over the window, as measured: players, the mod's fuel. 1 against
/// `bd77444565` (1,046,567 on `07155eef37`: E10's default asks the party, within
/// its gate, which only ratchets down); 100 and 1,000 against `07155eef37`, a body's
/// player found directly (E13), one boot each.
/// Re-set by perf-opt-1 (2026-11-19, engine `d3bc73a70b`, release, pinned): each the
/// lower of its pin and that run's measure, so no gate rose (the compiler's
/// optimiser, integer checks, map index and inlining).
/// Re-set by perf/cost-items (2026-11-21, engine `cf51a64ea5`, release, pinned): each
/// the lower of its pin and that run's measure, so no gate rose (criterion 4's cost
/// items: as the runs above).
/// Re-set by perf/trait-values-in-data (2026-11-21, engine `9d6c963cf2`, release,
/// pinned, the machine alone, no CI): each pickup's calls through its tasks' kinds no
/// longer decode (450,112 / 44,181,752 / 440,863,688 at `c9ad9c2` on this engine).
/// Re-set in batch Q2 (bulk-18 `7a5f8818d7`, as the runs above): as the final head measures,
/// with batch P's optional `was` (371,362 / 36,167,422 / 360,840,048 before).
const LOAD: [(usize, u64); 3] = [(1, 370_672), (100, 36_264_688), (1_000, 361_773_718)];

fn profile() -> &'static str {
    if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    }
}

/// `got` held to the gate a tenth over `measured` (none while 0: not yet set).
fn gated(what: &str, got: u64, measured: u64) {
    if measured == 0 {
        eprintln!("gate: {what}: {got} (no gate yet)");
        return;
    }
    let gate = measured + measured / 10;
    eprintln!("gate: {what}: {got} (gate {gate}, measured {measured})");
    assert!(got <= gate, "{what}: {got} is over its gate {gate}");
}

/// A quest of `tasks` (id, the item collected, the goal), requiring `requires`,
/// with `rewards` written as data.
fn quest(id: &str, requires: &[&str], tasks: &[(&str, &str, u32)], rewards: &str) -> String {
    let requires: Vec<String> = requires.iter().map(|r| format!("\"{r}\"")).collect();
    let tasks: Vec<String> = tasks
        .iter()
        .map(|(t, item, goal)| match *item {
            "frostcraft:ice_golem" => {
                format!("(id: \"{t}\", kind: Kill(creature: \"{item}\", count: {goal}))")
            }
            _ => format!("(id: \"{t}\", kind: Collect(item: \"{item}\", count: {goal}))"),
        })
        .collect();
    format!(
        "(id: \"{id}\", title: \"{id}\", at: (x: 0, y: 0), requires: [{}], tasks: [{}], rewards: [{rewards}])",
        requires.join(", "),
        tasks.join(", ")
    )
}

/// The chapter `game:load` of `quests`.
fn chapter(quests: &[String]) -> &'static str {
    let text = format!(
        "Chapter(id: \"game:load\", title: \"Load\", icon: \"game:wheat\", quests: [\n    {}\n])\n",
        quests.join(",\n    ")
    );
    Box::leak(text.into_boxed_str())
}

const FAR: u32 = 1_000_000;
const SEEDS: &str = "base:wheat_seeds";
const PETAL: &str = "game:night_petal";
const LANTERN: &str = "game:moon_lantern";

/// A ledger row: calls, fuel, wall time (µs), over the ledger's window.
type Row = (u64, u64, u64);

/// Every label's row of the ledger with a call in its window, by (mod, label).
fn labels(server: &mut Server) -> BTreeMap<(String, String), Row> {
    server
        .with_world(|world| {
            let costs = world.resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>();
            costs
                .labels(None)
                .into_iter()
                .filter(|r| r.stats.calls > 0)
                .map(|r| {
                    (
                        (r.module.to_string(), r.name.to_string()),
                        (r.stats.calls, r.stats.fuel, r.stats.wall_us),
                    )
                })
                .collect()
        })
        .unwrap()
}

/// Every entry's row with a call in the window, of `module`, summed.
fn entries(server: &mut Server, module: &'static str) -> Row {
    server
        .with_world(move |world| {
            let costs = world.resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>();
            costs
                .entries(Some(module))
                .into_iter()
                .fold((0, 0, 0), |a, r| {
                    (
                        a.0 + r.stats.calls,
                        a.1 + r.stats.fuel,
                        a.2 + r.stats.wall_us,
                    )
                })
        })
        .unwrap()
}

/// Every entry's row with a call in the window, by (mod, entry): the system runs,
/// which carry their wall time.
fn entry_rows(server: &mut Server) -> BTreeMap<(String, String), Row> {
    server
        .with_world(|world| {
            let costs = world.resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>();
            costs
                .entries(None)
                .into_iter()
                .filter(|r| r.stats.calls > 0)
                .map(|r| {
                    (
                        (r.module.to_string(), r.name.to_string()),
                        (r.stats.calls, r.stats.fuel, r.stats.wall_us),
                    )
                })
                .collect()
        })
        .unwrap()
}

/// The wall time of the run of `module` that holds the label's run: its entry's,
/// the one whose fuel is the least at or above the label's.
fn wall_of(server: &mut Server, module: &str, label: Row) -> u64 {
    let rows = entry_rows(server);
    eprintln!("entries: {rows:#?}");
    rows.iter()
        .filter(|((m, _), r)| m == module && r.1 >= label.1)
        .min_by_key(|(_, r)| r.1)
        .map(|(_, r)| r.2)
        .unwrap_or(0)
}

fn cost_window(server: &mut Server) -> u32 {
    server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                .window()
        })
        .unwrap()
}

/// The ledger's window passed with nothing in it: what comes next has it alone.
fn quiet(server: &mut Server, p: &mut P) {
    let w = cost_window(server) + 1;
    step(server, &mut [p], w);
    assert!(labels(server).is_empty(), "the window is quiet");
}

/// The one row whose label holds every word of `name`: one call, and its row.
fn one(rows: &BTreeMap<(String, String), Row>, name: &[&str]) -> Row {
    let found: Vec<_> = rows
        .iter()
        .filter(|((_, l), _)| name.iter().all(|w| l.contains(w)))
        .collect();
    assert_eq!(found.len(), 1, "one row of {name:?} in {rows:#?}");
    let (_, row) = found[0];
    assert_eq!(row.0, 1, "one run of {name:?}: {rows:#?}");
    *row
}

/// The rig with chapter `own`, and Ada in it, her book open.
fn with_chapter(own: &'static str) -> (Rig, P) {
    let mut r = rig(Setup {
        chapter: Some(own),
        ..Setup::default()
    });
    let mut ada = join(&mut r.server, "ada");
    step(&mut r.server, &mut [&mut ada], 20);
    (r, ada)
}

/// A pickup of one `item` by `p`, alone in the window: the ledger's rows after.
fn pickup_alone(
    server: &mut Server,
    p: &mut P,
    item: &'static str,
) -> BTreeMap<(String, String), Row> {
    quiet(server, p);
    let had = held(server, p.body, item);
    pick_up(server, p, item, &[1], had + 1);
    labels(server)
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn each_run() {
    support::home();
    let happened = ["Questbook", "happened"];
    let mut got = Vec::new();

    // One open quest of one task, and of two; the pickup counts for neither.
    let (mut r, mut ada) = with_chapter(chapter(&[quest("q1", &[], &[("a", PETAL, FAR)], "")]));
    let rows = pickup_alone(&mut r.server, &mut ada, SEEDS);
    eprintln!("one quest, one task ({}): {rows:#?}", profile());
    let mut one_task = one(&rows, &happened);
    one_task.2 = wall_of(&mut r.server, "game", one_task);
    // The call between mods, while this rig is up: a visit, against a ping.
    quiet(&mut r.server, &mut ada);
    request(
        &mut r.server,
        &ada,
        "patina-qreport:reporter",
        "ping",
        Vec::new(),
    );
    step(&mut r.server, &mut [&mut ada], 5);
    let mut ping = one(&labels(&mut r.server), &["ping"]);
    ping.2 = wall_of(&mut r.server, "patina-qreport", ping);
    quiet(&mut r.server, &mut ada);
    request(
        &mut r.server,
        &ada,
        "patina-qreport:reporter",
        "visit",
        Vec::new(),
    );
    step(&mut r.server, &mut [&mut ada], 5);
    let rows = labels(&mut r.server);
    eprintln!("a visit: {rows:#?}");
    let mut visit = one(&rows, &["visit"]);
    visit.2 = wall_of(&mut r.server, "patina-qreport", visit);
    r.server.shutdown().unwrap();

    let (mut r, mut ada) = with_chapter(chapter(&[quest(
        "q1",
        &[],
        &[("a", PETAL, FAR), ("b", LANTERN, FAR)],
        "",
    )]));
    let rows = pickup_alone(&mut r.server, &mut ada, SEEDS);
    let two_tasks = one(&rows, &happened);
    r.server.shutdown().unwrap();

    // Five open quests of two tasks; the pickup counts for one task.
    let five: Vec<String> = (1..=5)
        .map(|k| {
            let first = if k == 1 { SEEDS } else { PETAL };
            quest(
                &format!("q{k}"),
                &[],
                &[("a", first, FAR), ("b", LANTERN, FAR)],
                "",
            )
        })
        .collect();
    let (mut r, mut ada) = with_chapter(chapter(&five));
    let rows = pickup_alone(&mut r.server, &mut ada, SEEDS);
    let mut five_quests = one(&rows, &happened);
    five_quests.2 = wall_of(&mut r.server, "game", five_quests);
    let b = book(&mut r.server, ada.body);
    assert_eq!(b.counts.get("game:load/q1/a"), Some(&1), "{b:?}");
    r.server.shutdown().unwrap();

    // A pickup that completes a quest and opens the next, crediting the petals
    // Ada holds; then a claim of its two rewards.
    let (mut r, mut ada) = with_chapter(chapter(&[
        quest(
            "q1",
            &[],
            &[("seeds", SEEDS, 1)],
            "(id: \"bread\", kind: Items(item: \"base:bread\", count: 4)), (id: \"coins\", kind: CoinReward(amount: 50))",
        ),
        quest(
            "q2",
            &["q1"],
            &[("petals", PETAL, 8), ("golem", "frostcraft:ice_golem", 1)],
            "",
        ),
    ]));
    give(&mut r.server, "ada", PETAL, 3);
    step(&mut r.server, &mut [&mut ada], 3);
    let rows = pickup_alone(&mut r.server, &mut ada, SEEDS);
    let mut completes = one(&rows, &happened);
    completes.2 = wall_of(&mut r.server, "game", completes);
    let b = book(&mut r.server, ada.body);
    assert!(b.done.contains_key("game:load/q1"), "{b:?}");
    assert_eq!(b.counts.get("game:load/q2/petals"), Some(&3), "{b:?}");
    quiet(&mut r.server, &mut ada);
    claim(&mut r.server, &mut ada, "game:load/q1");
    let rows = labels(&mut r.server);
    eprintln!("a claim: {rows:#?}");
    let mut claimed = one(&rows, &["claim"]);
    claimed.2 = wall_of(&mut r.server, "game", claimed);
    assert_eq!(held(&mut r.server, ada.body, "base:bread"), 4);
    assert_eq!(gold(&mut r.server, ada.body), 50);
    r.server.shutdown().unwrap();

    got.push((one_task.1, one_task.2));
    got.push((two_tasks.1 - one_task.1, 0));
    got.push((five_quests.1, five_quests.2));
    got.push((completes.1, completes.2));
    got.push((claimed.1, claimed.2));
    got.push((visit.1 - ping.1, visit.2.saturating_sub(ping.2)));
    eprintln!("ping: {ping:?}; visit: {visit:?}");
    for ((what, measured), (fuel, us)) in RUNS.iter().zip(got) {
        eprintln!("each run ({}): {what}: {fuel} fuel, {us} us", profile());
        gated(what, fuel, *measured);
    }
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn players_picking_up() {
    support::home();
    // Three open quests of two tasks; a pickup of seeds counts for one task.
    let load = chapter(&[
        quest("q1", &[], &[("a", SEEDS, FAR), ("b", PETAL, FAR)], ""),
        quest(
            "q2",
            &[],
            &[("a", "base:bread", FAR), ("b", LANTERN, FAR)],
            "",
        ),
        quest(
            "q3",
            &[],
            &[("a", "game:wheat", FAR), ("b", PETAL, FAR)],
            "",
        ),
    ]);
    // Each row's fuel a pickup: flat in the players connected (E13's direct lookups).
    let mut each: Vec<(usize, f64)> = Vec::new();
    for (n, measured) in LOAD {
        // A thousand players' server takes a quarter of an hour at release: the
        // row runs there, where the gates are run, and not in the suite at dev.
        if n >= 1_000 && cfg!(debug_assertions) {
            eprintln!("players {n}: measured at release only");
            continue;
        }
        let mut r = rig(Setup {
            chapter: Some(load),
            ..Setup::default()
        });
        let s = &mut r.server;
        // Joined one by one; what the server sends the others meanwhile is
        // drained, so a thousand idle links hold nothing.
        let mut ps: Vec<P> = Vec::with_capacity(n);
        for i in 0..n {
            ps.push(join(s, &format!("p{i}")));
            if i % 25 == 24 {
                for p in &mut ps {
                    p.client.discard();
                }
            }
        }
        // A grid five metres apart, on the floor (a body spawns above it and
        // falls): each takes only the drops at its own feet.
        s.step(40).unwrap();
        let origin = support::position(s, ps[0].body);
        let at: Vec<glam::Vec3> = (0..n)
            .map(|i| {
                let side = (n as f64).sqrt().ceil() as usize;
                origin + glam::Vec3::new((i % side) as f32 * 5.0, 0.0, (i / side) as f32 * 5.0)
            })
            .collect();
        for (p, a) in ps.iter().zip(&at) {
            support::place(s, p.body, *a);
        }
        let w = cost_window(s);
        s.step(w + 40).unwrap();
        for p in &mut ps {
            p.client.discard();
        }
        let (mut runs, mut fuel, mut wall, mut drops) = (0u64, 0u64, 0u64, 0u64);
        let started = std::time::Instant::now();
        // The ledger keeps its last `w` ticks: read every `w`, the window's chunks
        // follow one another. No drop in the last 30 ticks, so every run is in it: base-items
        // holds a death's drop 20 ticks before anyone may pick it up.
        assert_eq!(WINDOW % w, 0, "the window is whole chunks of the ledger's");
        for t in 0..WINDOW {
            if t + 30 < WINDOW {
                for (i, a) in at.iter().enumerate() {
                    if (i as u32 * EVERY / n as u32) == t % EVERY {
                        s.drop_items(SEEDS, 1, a.to_array()).unwrap();
                        drops += 1;
                    }
                }
            }
            s.step(1).unwrap();
            if (t + 1) % 40 == 0 {
                for p in &mut ps {
                    p.client.discard();
                }
            }
            if (t + 1) % w == 0 {
                let (_, f, us) = entries(s, "game");
                let happened: u64 = labels(s)
                    .iter()
                    .filter(|((m, l), _)| {
                        m == "game" && l.contains("Questbook") && l.contains("happened")
                    })
                    .map(|(_, r)| r.0)
                    .sum();
                runs += happened;
                fuel += f;
                wall += us;
                for p in &mut ps {
                    p.client.discard();
                }
            }
        }
        let took = started.elapsed();
        let ground = on_the_ground(s).len();
        let first = support::position(s, ps[0].body);
        eprintln!(
            "players {n}: {ground} drops on the ground; the first player at {first} (placed at {}), \
             holding {} seeds",
            at[0],
            held(s, ps[0].body, SEEDS)
        );
        let counted: i64 = ps
            .iter()
            .map(|p| {
                book(s, p.body)
                    .counts
                    .get("game:load/q1/a")
                    .copied()
                    .unwrap_or(0)
            })
            .sum();
        eprintln!(
            "players {n} ({}): {drops} drops; {runs} happened runs ({:.3} a tick), {} pickups \
             counted; fuel {fuel} ({:.1} a tick); wall {wall} us ({:.2} us a tick); {:.1} s",
            profile(),
            runs as f64 / f64::from(WINDOW),
            counted,
            fuel as f64 / f64::from(WINDOW),
            wall as f64 / f64::from(WINDOW),
            took.as_secs_f64()
        );
        assert_eq!(counted as u64, drops, "every drop picked up and counted");
        assert_eq!(runs, drops, "a run a pickup");
        let per = fuel as f64 / runs as f64;
        eprintln!("players {n}: {per:.0} fuel a pickup");
        each.push((n, per));
        gated(
            &format!("{n} players: the mod's fuel over the window"),
            fuel,
            measured,
        );
        let problems = support::notices(s);
        assert!(problems.is_empty(), "{problems:#?}");
        drop(ps);
        r.server.shutdown().unwrap();
    }
    // A pickup costs the same however many are connected: 1,000 players' within 3%
    // of 100's (where 1,000 ran: at release).
    let at = |n: usize| each.iter().find(|(m, _)| *m == n).map(|(_, p)| *p);
    if let (Some(hundred), Some(thousand)) = (at(100), at(1_000)) {
        let off = (thousand - hundred).abs() / hundred;
        eprintln!(
            "a pickup at 1,000 players against 100: {:+.2}%",
            100.0 * (thousand - hundred) / hundred
        );
        assert!(
            off <= 0.03,
            "a pickup's fuel grows with the players connected: {hundred:.0} at 100, {thousand:.0} at 1,000"
        );
    }
}
