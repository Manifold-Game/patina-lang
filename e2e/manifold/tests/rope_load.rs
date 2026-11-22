//! Rung 14 under load (stage 8): what the rope costs a client's frame, on an
//! observer's machine (the engine's harness client, E1), with 1, 10 and 100 anchored
//! ropes in its view (`specs/rung-14.md`, section 4). Fuel is the module's own
//! instructions in the frame system (deterministic); the time is the observer's whole
//! frame (the engine's frame systems, the poses, the frame driver and the mod), a
//! mean over 600 frames. Both are gated at what was measured and a tenth, rounded
//! down. The figures mean something only at release, the test binary pinned to the
//! laptop's full-speed cores (`taskset -c 0-3`) and the machine held alone: a release
//! gate, which the suite ignores and `release-gates.sh` runs. Run without
//! optimisation, the test says so and stops.
//!
//! The ropes are things of an archetype with the grapple and the rope, their anchor
//! set as the grapple's server code sets it, on a grid three metres apart in front of
//! the observer; the observer's own body carries the rope too, with no anchor.
//!
//! **Flatness** is asserted, not gated: a further rope costs the same fuel from 10
//! to 100 as from 1 to 10, within 3%.
//!
//! **The walk alone** is printed, not gated: what a further entity costs a frame when
//! the mod walks it, opens its frames and calls an empty `on frame` (a client
//! component `Still` with the rope's need), against nothing in view. The rest of a
//! further rope's fuel is its `if let` and its drawing.

mod support;

use std::time::Instant;

use manifold_client_state::overlay::protocol::FrameShape;
use manifold_mod_test::{ModTest, ServeOptions, Server, Viewer, ViewerOptions};
use support::{Session, copy_sources, player_pack, repo};

const MOD: &str = "patina-grapple";
const PUBLIC: &str = "patina-grapple:grapple--public";
const ROPE: &str = "patina-grapple:grapple_rope";
const ROPE_SETTINGS: &str = "patina-grapple:grapple_rope--settings";
const STILL_PART: &str = "patina-grapple:still";
const DT: f32 = 1.0 / 60.0;
const FRAMES: u32 = 600;

const GRAPPLE_PARTS: &[&str] = &[
    "patina-grapple:grapple",
    "patina-grapple:grapple--public",
    "patina-grapple:grapple--settings",
    "base:cooldown",
    "base:cooldown--settings",
    "patina-grapple:spotter",
    "patina-grapple:spotter--public",
];

/// The gates: fuel a frame (the mean over [`FRAMES`]) at 1, 10 and 100 ropes in
/// view, and the observer's frame in microseconds at 100. Beside each, what it
/// measured when the gates were asserted (release, pinned, the lease alone; engine
/// `58f1705998`).
// 2,275 / 12,868 / 118,798, re-set by perf-opt-1 (2026-11-19, engine `d3bc73a70b`;
// 2,281 / 12,928 / 119,398 before)
// 1,679 / 9,590 / 88,700, re-set by perf/cost-items (2026-11-21, engine `cf51a64ea5`):
// a client run loads only what its body reads and writes back its vars only when it
// changes one (criterion 4's C07); a further rope 879 fuel, from 1,177.
const FUEL_GATES: [(usize, u64); 3] = [(1, 1_846), (10, 10_549), (100, 97_570)];
// 160 and 167 µs at full power (engine `44c802c4dd`, 2026-11-18). Re-set by the
// orchestrator to the higher + 10%, from 1,533: that gate was set while the laptop's
// cores were locked at about 600 MHz (2026-11-17 17:34 to 2026-11-18 12:18).
// Held by the median of [`support::WINDOWS`] windows of [`FRAMES`] frames since
// ENG-363 (gates/median-windows): one disrupted window can't fail it.
const TIME_GATE_100_US: Option<u64> = Some(183);

const STILL: &str = "// The rope's need, walked, and nothing drawn.
client component Still {
    needs grapple: Grapple

    on frame { }
}
";

fn rig(still: bool) -> (Server, Viewer, glam::Vec3, tempfile::TempDir) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    std::fs::write(
        dir.join("scripts/grapple_rope.pta"),
        std::fs::read_to_string(repo().join("examples/scripts/08-grapple/grapple_rope.pta"))
            .unwrap(),
    )
    .unwrap();
    if still {
        std::fs::write(dir.join("scripts/still.pta"), STILL).unwrap();
    }
    // The stand-ins' data, and base-logic's Cooldown and base-player's Pull with what
    // they need (ladder-on-base).
    let deps = support::standins_and_base(&["base-logic", "base-player"]);
    let mut session = Session::open(&dir, &deps);
    let grapple = session.file("grapple.pta");
    session
        .save("grapple.pta", &grapple)
        .expect("the grapple and its rope compile");
    let players = tmp.path().join("patina-e2e-ropes");
    let mut carried: Vec<&str> = GRAPPLE_PARTS.to_vec();
    carried.extend([ROPE, ROPE_SETTINGS]);
    player_pack(&players, "patina-e2e-ropes", &carried, true);
    support::players_on_base_player(&players);
    let archetype = |name: &str, parts: &[&str]| {
        let parts: String = parts
            .iter()
            .map(|p| format!("        \"{p}\": (),\n"))
            .collect();
        support::write(
            &players,
            &format!("data/archetypes/{name}.ron"),
            &format!(
                "Archetype(id: \"patina-e2e-ropes:{name}\", persistence: External,\n    components: {{\n        \"manifold-sim:position\": (),\n{parts}    }},\n)\n"
            ),
        );
    };
    archetype("roped", &carried);
    if still {
        let mut parts = GRAPPLE_PARTS.to_vec();
        parts.push(STILL_PART);
        archetype("still", &parts);
    }
    let mut test = ModTest::at(&dir);
    for d in &deps {
        test = test.with_dev_mod(d);
    }
    let booted = test.with_dev_mod(&players).boot().expect("the mod boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block("patina-e2e-ropes:floor"),
        )
        .expect("a development session");
    let mut viewer = server
        .join_viewer("Watcher", ViewerOptions { player_model: None })
        .expect("a player joins");
    server
        .step_with_viewers(&mut [], &mut [&mut viewer], 60)
        .unwrap();
    let player = viewer.player_id().expect("joined");
    let body = support::body_of(&mut server, player).expect("a body");
    let at = support::position(&mut server, body);
    (server, viewer, at, tmp)
}

/// A thing of `archetype` (with the grapple) at `at`, its anchor two metres above it.
fn anchored(server: &mut Server, archetype: &str, at: glam::Vec3) -> u64 {
    let thing = support::spawn(server, &format!("patina-e2e-ropes:{archetype}"), at);
    let mut public = vec![1u8];
    for x in [at.x, at.y + 2.0, at.z] {
        public.extend(f64::from(x).to_le_bytes());
    }
    let id = patina_manifold::decls::type_id(PUBLIC);
    server
        .with_world(move |world| {
            let e = manifold_ecs::Entity::from_bits(thing).unwrap();
            let tick = world.tick() as u64;
            let mut bag = world
                .hecs_ref()
                .get::<&mut manifold_engine::DynComponents>(e.0)
                .unwrap();
            bag.set(id, public, tick);
        })
        .unwrap();
    thing
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn ropes_in_view() {
    if cfg!(debug_assertions) {
        eprintln!("rope_load: the figures are release ones; run it with --release, pinned");
        return;
    }
    let (mut server, mut viewer, origin, _tmp) = rig(false);
    let mut things = Vec::new();
    let mut rows: Vec<(usize, u64, u64)> = Vec::new();
    // Each row's windows' µs a frame.
    let mut windows: Vec<Vec<f64>> = Vec::new();
    for n in [1usize, 10, 100] {
        while things.len() < n {
            let k = things.len();
            things.push(anchored(&mut server, "roped", origin + grid(k)));
        }
        server
            .step_with_viewers(&mut [], &mut [&mut viewer], 40)
            .unwrap();
        assert_eq!(
            viewer.entities_with(ROPE).len(),
            n + 1,
            "the observer sees {n} ropes and its own body"
        );
        warm(&mut viewer);
        let drawn = viewer
            .shapes(MOD)
            .iter()
            .filter(|s| matches!(s.shape, FrameShape::Rope { .. }))
            .count();
        assert_eq!(drawn, n, "{n} ropes drawn");
        // [`support::WINDOWS`] windows back to back, and the median of each figure
        // (ENG-363): the time is an `Instant`'s, not the engine's rolling ledger.
        let each: Vec<(u64, u64)> = (0..support::WINDOWS)
            .map(|_| measure(&mut viewer))
            .collect();
        let median = |of: fn(&(u64, u64)) -> u64| {
            support::median_of(&each.iter().map(|w| of(w) as f64).collect::<Vec<_>>()) as u64
        };
        rows.push((n, median(|w| w.0), median(|w| w.1)));
        windows.push(each.iter().map(|w| w.1 as f64).collect::<Vec<_>>());
    }
    println!("| Ropes in view | Fuel a frame | Fuel a further rope | The observer's frame |");
    println!("|---|---|---|---|");
    let mut prev: Option<(usize, u64)> = None;
    let mut further = Vec::new();
    for ((n, fuel, us), w) in rows.iter().zip(&windows) {
        let per = prev.map(|(pn, pf)| (fuel - pf) / (*n - pn) as u64);
        if let Some(p) = per {
            further.push(p);
        }
        println!(
            "| {n} | {fuel} | {} | {us} µs (windows {}) |",
            per.map_or("".into(), |p| p.to_string()),
            support::spread(w, 0)
        );
        prev = Some((*n, *fuel));
    }
    // Flat: a further rope costs the same from 10 to 100 as from 1 to 10.
    let (a, b) = (further[0] as f64, further[1] as f64);
    assert!(
        (b - a).abs() / a <= 0.03,
        "a further rope's fuel: {a} from 1 to 10, {b} from 10 to 100"
    );
    for ((n, gate), (_, fuel, _)) in FUEL_GATES.iter().zip(&rows) {
        if *gate > 0 {
            assert!(
                fuel <= gate,
                "{n} ropes: {fuel} fuel a frame over its gate {gate}"
            );
        }
    }
    let (_, _, us100) = rows[2];
    if let Some(gate) = TIME_GATE_100_US {
        assert!(
            us100 <= gate,
            "100 ropes: {us100} µs a frame (the median of its windows {}) over its gate {gate}",
            support::spread(&windows[2], 0)
        );
    }
}

/// The `k`th thing's place: a grid three metres apart in front of the observer.
fn grid(k: usize) -> glam::Vec3 {
    glam::Vec3::new(
        (k % 10) as f32 * 3.0 - 13.5,
        0.0,
        (k / 10) as f32 * 3.0 + 6.0,
    )
}

fn warm(viewer: &mut Viewer) {
    for _ in 0..30 {
        viewer.frame(DT);
    }
}

/// The mean fuel a frame and the observer's mean frame in microseconds, over
/// [`FRAMES`].
fn measure(viewer: &mut Viewer) -> (u64, u64) {
    let mut fuel = 0u64;
    let started = Instant::now();
    for _ in 0..FRAMES {
        viewer.frame(DT);
        fuel += viewer.frame_stats().last_frame_fuel;
    }
    let us = started.elapsed().as_micros() as u64 / u64::from(FRAMES);
    (fuel / u64::from(FRAMES), us)
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn the_walk_alone() {
    if cfg!(debug_assertions) {
        eprintln!("rope_load: the figures are release ones; run it with --release, pinned");
        return;
    }
    let (mut server, mut viewer, origin, _tmp) = rig(true);
    warm(&mut viewer);
    let (none, _) = measure(&mut viewer);
    for k in 0..100 {
        anchored(&mut server, "still", origin + grid(k));
    }
    server
        .step_with_viewers(&mut [], &mut [&mut viewer], 40)
        .unwrap();
    assert_eq!(viewer.entities_with(STILL_PART).len(), 100);
    warm(&mut viewer);
    let (hundred, _) = measure(&mut viewer);
    println!(
        "the walk alone: {none} fuel a frame with none in view, {hundred} with 100: {} a \
         further entity",
        (hundred - none) / 100
    );
}
