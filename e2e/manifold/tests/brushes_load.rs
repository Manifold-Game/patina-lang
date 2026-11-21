//! Rung 16's costs (stage 6, `specs/rung-16.md` section 4): what a compiled brush
//! costs Enki's calls. The calls are Enki's own: its `BrushRun` makes them, in its
//! batches, as its client half's preview and its server's stroke make them, over the
//! world the server holds. They run on the client's copy of the brush mod loaded on
//! the game-module sandbox, as a delivered mod loads: its kernel is metered, and every
//! call starts as made (engine E2), so a call's fuel is a function of its input alone.
//!
//! - **Fuel per target at a full batch** (strata): one call over one target (the
//!   call's base, near enough), and the first call of a stroke of more than a batch
//!   (4,096 targets). A target's fuel must leave a full batch inside the most a call
//!   is granted ((8,000,000 − base) / 4,096): past it is a defect of the compiled
//!   code, never a hint to raise (q8).
//! - **A reference stroke**: strata over a radius-8 sphere, about 2,100 targets:
//!   its calls, its fuel and the cells it changes.
//! - **The preview's latency**: a hover footprint (a radius-5 sphere, 515 targets):
//!   its calls, the client ticks they take (Enki's preview makes two calls a tick)
//!   and the time of a call, the best of [`TIMES`].
//!
//! - **Throughput across lanes** (stage 8; engine E3, Enki K6): strata's full batch,
//!   as Enki makes it for the lanes, run [`LANE_CALLS`] times a round on job lanes of
//!   the test's own over the same copy of the mod, on 1, 2 and as many lanes as the
//!   test's CPUs hold with one left over ([`lane_counts`]: 3 on the four the gates
//!   pin); each call answers what the tick path answers, for the same fuel. Gated: a
//!   full batch's time on one lane (a round's time × lanes / calls), the median of
//!   [`LANE_ROUNDS`], which stays flat as lanes are added.
//!
//! Fuel is gated at what was measured and a tenth, rounded down. The times are gated
//! the same way, and means something only at release, the test binary pinned to the
//! laptop's full-speed cores and the machine held alone: a release gate, which the
//! suite ignores and `release-gates.sh` runs. Run without optimisation, the test says
//! so and stops.

mod enki_support;
mod support;

use std::time::{Duration, Instant};

use enki_brush_api::OptionValues;
use enki_script::stroke::BrushShape;
use enki_support::{
    ClientHost, ClientSide, ClientWorld, MOD, Preview, Rig, brush_ref, brush_run, preview, rig,
};

/// The most fuel the engine grants one kernel call
/// (`manifold_hook_abi::fuel::CALL_FUEL_CAP`).
const CALL_CAP: u64 = manifold_hook_abi::fuel::CALL_FUEL_CAP;

/// Targets in a full batch (`enki_brush_api::wire::BATCH_TARGETS`).
const FULL: u64 = enki_brush_api::wire::BATCH_TARGETS as u64;

/// How often the preview's call is timed: its best time is gated.
const TIMES: u32 = 20;

/// The gates: each figure at most this. Beside each, what it measured when the gates
/// were asserted. `None`: printed, not gated yet.
struct Gates {
    /// Strata's call over one target.
    one_target: Option<u64>,
    /// Strata's fuel a target, from a call of 343 (less the one target's).
    per_target: Option<u64>,
    /// Strata's call over a full batch, 4,096 targets.
    full_batch: Option<u64>,
    /// The reference stroke's fuel, all its calls.
    reference: Option<u64>,
    /// The preview's call, microseconds.
    preview_us: Option<u64>,
}

/// Measured at release on the laptop, pinned to CPUs 0-3 with the machine held
/// alone, engine `6d2df9a353` and Enki `790c6c9`, the brush mod's fuel hint 8,032 +
/// 1,951 a row (a call granted 7,999,328).
const GATES: Gates = Gates {
    // 7,302
    one_target: Some(8_032),
    // 1,101 (the share is 1,951)
    per_target: Some(1_211),
    // 4,640,123: 1,132 a target
    full_batch: Some(5_104_135),
    // 2,882,715: 2,553 targets in 1 call, 2,528 cells changed
    reference: Some(3_170_986),
    // 61, 60, 60 and 61 µs in four runs: the highest and a tenth
    preview_us: Some(67),
};

/// Full batches a timed round sends to the lanes.
const LANE_CALLS: u32 = 192;

/// Rounds each lane count is timed: the median is gated.
const LANE_ROUNDS: usize = 7;

/// The lane gates: a full batch's time on one lane, µs, by lane count. `None`: printed,
/// not gated yet. Measured at release on the laptop, pinned to CPUs 0-3 with the machine
/// held alone. One and two lanes, on engine `42525c6d6d` and Enki `fc8cd2b`, in three
/// runs: 227, 223 and 221 µs on one lane; 232, 231 and 235 on two. Three lanes, on
/// engine `920b3b2433` and Enki `fc8cd2b`, in three runs: 258, 248 and 252 µs (one and
/// two lanes then 225 to 227 and 232 to 235). Each gate is the highest and a tenth.
///
/// Four lanes aren't gated: the gates' four pinned CPUs leave none for the test's own
/// thread, and the laptop has no fifth full-speed core to give it. Four lanes on four
/// CPUs measured 267 to 344 µs a batch from run to run (1.2x to 1.51x one lane), and one
/// run's rounds spread from 12.9 to 18.8 ms: `wait_settled` wakes the submitting thread
/// at each call's end, 192 times a round, and with every CPU taken each wake takes a
/// lane's. The lanes waited for a CPU 11% to 25% of their time on four, against 0.5% to
/// 3.2% on three.
///
/// Three lanes take 1.10x to 1.15x what one does a batch. A full batch grows the brush
/// mod's memory past its one page of heap, so every call's instance is remade (E2): 22 µs
/// a call on one lane, 30 on three, and the call's own memory faulted in anew. A heap
/// that holds a full batch stops the remaking, but each call's reset then costs 83 µs,
/// more than the remaking: that waits for a cheaper reset in the engine.
const LANE_GATES: [(u32, Option<u64>); 4] =
    [(1, Some(249)), (2, Some(258)), (3, Some(283)), (4, None)];

/// The lane counts timed: 1, 2 and as many as the test's CPUs (the set it is pinned
/// to) hold with one left over for its own thread, at most 4, as a host runs. A lane
/// sharing its CPU measures the scheduler, not the lane: see [`LANE_GATES`].
fn lane_counts() -> Vec<u32> {
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
    let most = u32::try_from(cpus.saturating_sub(1))
        .unwrap_or(4)
        .clamp(1, 4);
    let mut counts = vec![1, 2, most];
    counts.retain(|&n| n <= most);
    counts.dedup();
    counts
}

/// Each of the process's threads, by id: its name, its time on a CPU and its time
/// waiting for one, ns (Linux's `/proc/self/task/*/schedstat`; empty elsewhere).
fn cpu_times() -> std::collections::BTreeMap<u64, (String, u64, u64)> {
    let mut threads = std::collections::BTreeMap::new();
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
        return threads;
    };
    for task in tasks.flatten() {
        let Ok(id) = task.file_name().to_string_lossy().parse::<u64>() else {
            continue;
        };
        let (Ok(name), Ok(stat)) = (
            std::fs::read_to_string(task.path().join("comm")),
            std::fs::read_to_string(task.path().join("schedstat")),
        ) else {
            continue;
        };
        let mut f = stat
            .split_whitespace()
            .map(|n| n.parse::<u64>().unwrap_or(0));
        let (on, waiting) = (f.next().unwrap_or(0), f.next().unwrap_or(0));
        threads.insert(id, (name.trim().to_string(), on, waiting));
    }
    threads
}

/// The lanes' time on a CPU and waiting for one between two [`cpu_times`], and the
/// other threads', ms: whether each lane had a CPU of its own.
fn print_cpu_times(
    lanes: u32,
    before: &std::collections::BTreeMap<u64, (String, u64, u64)>,
    after: &std::collections::BTreeMap<u64, (String, u64, u64)>,
) {
    if after.is_empty() {
        return;
    }
    let (mut lane, mut other) = ([0u64; 2], [0u64; 2]);
    for (id, (name, on, waiting)) in after {
        let (on0, waiting0) = before.get(id).map_or((0, 0), |t| (t.1, t.2));
        // A lane thread is `manifold-job-lane-N`, cut to 15 bytes.
        let sum = if name.starts_with("manifold-job-la") {
            &mut lane
        } else {
            &mut other
        };
        sum[0] += on - on0;
        sum[1] += waiting - waiting0;
    }
    eprintln!(
        "lanes: {lanes}: the lanes ran {:.1} ms and waited {:.1} ms for a CPU ({:.1}%); the test's other threads ran {:.1} ms and waited {:.1} ms",
        lane[0] as f64 / 1e6,
        lane[1] as f64 / 1e6,
        lane[1] as f64 * 100.0 / lane[0].max(1) as f64,
        other[0] as f64 / 1e6,
        other[1] as f64 / 1e6,
    );
}

fn gated(what: &str, measured: u64, gate: Option<u64>) {
    match gate {
        Some(gate) => {
            eprintln!("gate: {what}: {measured} (gate {gate})");
            assert!(
                measured <= gate,
                "{what}: {measured} is over its gate {gate}"
            );
        }
        None => eprintln!("gate: {what}: {measured} (no gate yet)"),
    }
}

/// Strata's run over one dab at its options' defaults, metered.
fn strata(
    rig: &mut Rig,
    side: &ClientSide,
    at: [i32; 3],
    shape: BrushShape,
    radius: u16,
) -> Preview {
    let world: ClientWorld = rig.client_world(at, radius);
    preview(
        side,
        &world,
        "strata",
        at,
        shape,
        radius,
        1,
        &OptionValues(Vec::new()),
    )
}

/// A call's fuel: every call here is metered.
fn fuel(p: &Preview, i: usize) -> u64 {
    p.calls[i].fuel.expect("a metered call")
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn what_a_compiled_brush_costs_enki() {
    if cfg!(debug_assertions) {
        eprintln!(
            "brushes_load: built without optimisation; its figures mean something only at release (release-gates.sh)"
        );
        return;
    }
    let mut rig = rig();
    let side = ClientSide::load(&mut rig, true);
    // What each of the brush mod's calls is granted: its `[[extends]]` fuel hint's
    // line at the point's rows, clamped by the host.
    let grant = side
        .hub()
        .call_grant(enki_brush_api::wire::POINT, enki_support::MOD)
        .expect("the brush mod extends enki:brush");
    eprintln!("the brush mod's grant a call: {grant:?}");
    // Every target in the floor, under its top: strata writes a band at each.
    let deep = [0, rig.top - 9, 0];

    // One target (a cube of radius 0): the call's base, near enough.
    let one = strata(&mut rig, &side, deep, BrushShape::Cube, 0);
    assert_eq!(one.calls.len(), 1);
    assert_eq!(one.calls[0].targets, 1);
    let base = fuel(&one, 0);
    // A target, from a call of 343 (a cube of radius 3), which any grant covers.
    let some = strata(&mut rig, &side, deep, BrushShape::Cube, 3);
    assert_eq!(some.calls.len(), 1);
    let n = some.calls[0].targets;
    assert_eq!(n, 343);
    let per_target = (fuel(&some, 0) - base) / (n - 1);
    let share = (CALL_CAP - base) / FULL;
    let needs = base + per_target * FULL;
    eprintln!(
        "strata: one target {base} fuel; {n} targets {}; {per_target} a target (the share {share}); a full batch needs {needs}, a call is granted {}",
        fuel(&some, 0),
        grant.fuel
    );
    assert!(
        per_target < share,
        "strata costs {per_target} fuel a target, past the share {share}: a full batch can't finish (q8)"
    );

    // A full batch (a cube of radius 8: 4,913 targets, its first call 4,096) and the
    // reference stroke (a radius-8 sphere), when a call's grant covers them: the
    // mod's fuel hint is what makes it.
    let (mut full_batch, mut all) = (None, None);
    if needs <= grant.fuel {
        // From the floor's lowest layer: a cube of radius 8 lists its targets layer
        // by layer from the bottom, so its first 4,096 are all floor.
        let low = [0, rig.top - 7, 0];
        let full = strata(&mut rig, &side, low, BrushShape::Cube, 8);
        assert_eq!(full.calls[0].targets, FULL, "{:?}", full.calls);
        let batch = fuel(&full, 0);
        full_batch = Some(batch);
        eprintln!(
            "strata: a full batch {batch} fuel, {} a target",
            batch / FULL
        );
        let reference = strata(&mut rig, &side, low, BrushShape::Sphere, 8);
        let targets: u64 = reference.calls.iter().map(|c| c.targets).sum();
        let fuel_all: u64 = (0..reference.calls.len())
            .map(|i| fuel(&reference, i))
            .sum();
        eprintln!(
            "reference stroke (strata, sphere r8): {targets} targets, {} calls, {fuel_all} fuel, {} cells changed",
            reference.calls.len(),
            reference.changes.len()
        );
        all = Some(fuel_all);
    } else {
        eprintln!(
            "strata: a full batch ({needs}) is past a call's grant ({}): the brush mod's fuel hint is missing or under its cost",
            grant.fuel
        );
    }

    // The preview of a hover footprint: a radius-5 sphere at the floor's top.
    let hover = [0, rig.top - 5, 0];
    let world = rig.client_world(hover, 5);
    let mut best = Duration::MAX;
    let mut last = None;
    for _ in 0..TIMES {
        let p = preview(
            &side,
            &world,
            "strata",
            hover,
            BrushShape::Sphere,
            5,
            1,
            &OptionValues(Vec::new()),
        );
        let took: Duration = p.calls.iter().map(|c| c.took).sum();
        best = best.min(took / p.calls.len() as u32);
        last = Some(p);
    }
    let p = last.expect("timed");
    let targets: u64 = p.calls.iter().map(|c| c.targets).sum();
    // A hover footprint is one call, in the tick it is hovered.
    assert_eq!((p.calls.len(), p.ticks), (1, 1), "{:?}", p.calls);
    eprintln!(
        "preview (strata, sphere r5): {targets} targets, {} calls in {} client ticks, best {} µs a call",
        p.calls.len(),
        p.ticks,
        best.as_micros()
    );

    gated("strata, one target (fuel)", base, GATES.one_target);
    gated("strata, a target (fuel)", per_target, GATES.per_target);
    match (full_batch, all) {
        (Some(full), Some(all)) => {
            gated("strata, a full batch (fuel)", full, GATES.full_batch);
            gated("the reference stroke (fuel)", all, GATES.reference);
        }
        _ => assert!(
            GATES.reference.is_none(),
            "a full batch is past a call's grant: the mod's fuel hint is missing or under its cost"
        ),
    }
    gated(
        "the preview's call (µs)",
        best.as_micros() as u64,
        GATES.preview_us,
    );
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn cell_throughput_across_lanes() {
    if cfg!(debug_assertions) {
        eprintln!(
            "brushes_load: built without optimisation; its figures mean something only at release (release-gates.sh)"
        );
        return;
    }
    let mut rig = rig();
    let side = ClientSide::load(&mut rig, true);
    // A full batch: the first of a cube of radius 8 from the floor's lowest layer,
    // all floor, as Enki makes it for the lanes.
    let low = [0, rig.top - 7, 0];
    let world = rig.client_world(low, 8);
    let mut run = brush_run(
        &side,
        &world,
        "strata",
        low,
        BrushShape::Cube,
        8,
        1,
        &OptionValues(Vec::new()),
    );
    let mut host = ClientHost {
        world: &world,
        hub: side.hub(),
        costs: Vec::new(),
    };
    let input = run
        .lane_call(&mut host, true)
        .expect("strata's batch")
        .expect("a final batch");
    let request =
        <enki_brush_api::wire::ApplyRequest as enki_brush_api::wire::Message>::decode(&input)
            .expect("Enki's request");
    assert_eq!(request.targets.len() as u64, FULL);
    let id = brush_ref("strata").id;
    side.hub().begin_period();
    let tick = side
        .hub()
        .invoke_metered("enki", MOD, enki_brush_api::wire::POINT, &id, &input);
    assert!(tick.output.is_ok(), "{:?}", tick.output);
    let fuel = tick.cost.expect("a metered call").used;
    eprintln!(
        "lanes: a full batch: {FULL} targets, {} bytes in, {fuel} fuel",
        input.len()
    );
    let counts = lane_counts();
    eprintln!(
        "lanes: timed on {counts:?}, the test given {} CPUs",
        std::thread::available_parallelism().map_or(1, |n| n.get())
    );
    let mut measured = Vec::new();
    for lanes in counts {
        let on = side.lanes(lanes);
        // Each lane's instance built before the clock starts.
        for _ in 0..lanes * 2 {
            on.submit(side.hub(), &id, input.clone(), 0);
        }
        on.settle(side.hub());
        let warm = on.kernels.resets();
        side.hub().take_runs();
        let mut times = Vec::new();
        let before = cpu_times();
        for round in 0..LANE_ROUNDS {
            let inputs: Vec<Vec<u8>> = (0..LANE_CALLS).map(|_| input.clone()).collect();
            let started = Instant::now();
            for input in inputs {
                on.submit(side.hub(), &id, input, round as u64 + 1);
            }
            assert!(on.hub.shared().wait_settled(Duration::from_secs(120)));
            times.push(started.elapsed());
            let replies = on.settle(side.hub());
            assert_eq!(replies.len(), LANE_CALLS as usize);
            for reply in &replies {
                assert_eq!(
                    reply.output, tick.output,
                    "{lanes} lanes answer as the tick"
                );
                assert_eq!(
                    reply.cost.map(|c| c.used),
                    Some(fuel),
                    "{lanes} lanes: a call's fuel is the tick's"
                );
            }
        }
        print_cpu_times(lanes, &before, &cpu_times());
        // How the lanes' calls started, and their time on the lane.
        let r = on.kernels.resets();
        let calls = (LANE_ROUNDS as u64) * u64::from(LANE_CALLS);
        let runs = side.hub().take_runs();
        let (lane_calls, lane_wall) = runs
            .iter()
            .filter(|run| run.lane)
            .fold((0u64, 0u64), |(c, w), run| {
                (c + u64::from(run.calls), w + run.wall_ns)
            });
        assert_eq!(lane_calls, calls, "{runs:?}");
        eprintln!(
            "lanes: {lanes}: a call {:.0} µs on its lane; starts: {} built, {} reset ({:.1} blocks of 4 KiB a reset), {} fresh, {:.1} µs a call",
            lane_wall as f64 / 1000.0 / calls as f64,
            r.built - warm.built,
            r.resets - warm.resets,
            (r.blocks - warm.blocks) as f64 / ((r.resets - warm.resets).max(1)) as f64,
            r.fresh - warm.fresh,
            (r.time - warm.time).as_secs_f64() * 1e6 / calls as f64,
        );
        let mut sorted = times.clone();
        sorted.sort();
        let median = sorted[LANE_ROUNDS / 2];
        let a_lane = median.as_secs_f64() * 1e6 * f64::from(lanes) / f64::from(LANE_CALLS);
        eprintln!(
            "lanes: {lanes}: {LANE_CALLS} full batches in {:.1} ms (median of {:?} ms): {:.0} batches a second, {:.1} M targets a second; {a_lane:.0} µs a batch on a lane",
            median.as_secs_f64() * 1e3,
            times
                .iter()
                .map(|t| (t.as_secs_f64() * 1e4).round() / 10.0)
                .collect::<Vec<_>>(),
            f64::from(LANE_CALLS) / median.as_secs_f64(),
            f64::from(LANE_CALLS) * FULL as f64 / median.as_secs_f64() / 1e6,
        );
        measured.push((lanes, a_lane));
    }
    let one = measured[0].1;
    for (lanes, a_lane) in &measured {
        eprintln!(
            "lanes: {lanes}: a batch on a lane takes {:.2}x what it takes on one lane alone",
            a_lane / one
        );
    }
    for (lanes, a_lane) in &measured {
        let gate = LANE_GATES
            .iter()
            .find(|(n, _)| n == lanes)
            .and_then(|(_, gate)| *gate);
        gated(
            &format!("{lanes} lanes, a full batch on a lane (µs)"),
            a_lane.round() as u64,
            gate,
        );
    }
}
