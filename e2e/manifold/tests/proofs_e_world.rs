//! Decided rules of settings, loops, the day and the world's things that only a running
//! engine shows (decision-proofs, unit r5/proofs-e2e), on the test mod
//! `tests/mods/patina-proofs-e` (`scripts/world.pta`):
//!
//! - `settings_hear_a_new_default_and_an_unset_read_fails_the_run`: a setting
//!   pointing at a beacon is read; an unset one fails the run; a
//!   live edit's new default reaches a thing nobody tuned (`.new_default`).
//! - `a_pointed_at_thing_is_not_despawned_by_code_and_destroyed_clears_the_setting`
//!   (ignored: not built):
//!   the beacon can't despawn itself while it is pointed at; destroyed, the setting is
//!   cleared (`.cleared`), and reading it fails naming it.
//! - `a_loop_goes_over_the_list_as_it_began_and_a_filter_skips_what_does_not_match`: a
//!   loop that despawns every mark as it goes over them; one over the marks that takes
//!   only those carrying a beacon.
//! - `dawn_and_dusk_are_heard_only_by_a_worlds_components_and_the_day_is_its_declared_length`:
//!   a `Rooster` on the world and one on an entity; only the world's hears the sun; the
//!   day's length read under a time scale of 10 is the planet's.
//! - `a_stat_key_the_game_lacks_fails_the_run`.
//! - `an_acts_function_is_undone_with_its_callers_run`: a struct's `acts` function
//!   spawns a beacon in the caller's run; a run that fails after it spawns none.

mod proofs_e_rig;
mod support;

use manifold_engine::dyn_value::DynScalar;
use proofs_e_rig::{MOD, int, rig};

/// The tuned thing's synced part: edits, defaults, cleared, level_seen, read.
fn tuned(r: &mut proofs_e_rig::Rig, e: u64) -> Vec<i64> {
    r.ints(e, "tuned--public")
}

#[test]
fn settings_hear_a_new_default_and_an_unset_read_fails_the_run() {
    let mut r = rig();
    let pointed = r.spawn("tuned", 2.0);
    let unset = r.spawn("tuned", 3.0);
    let beacon = r.spawn("beacon", 1.0);
    r.ticks(4);
    let ada = r.ada();
    let id = r.durable(beacon);
    // `mark` is the second setting.
    support::set_setting(
        &mut r.server,
        pointed,
        &format!("{MOD}:tuned--settings"),
        1,
        DynScalar::I64(id as i64),
    );
    r.ticks(4);
    assert_eq!(tuned(&mut r, pointed), [1, 0, 0, 3, 0], "an edit");
    r.request(ada, pointed, "tuned", "read_mark", vec![], false)
        .unwrap();
    r.ticks(4);
    assert_eq!(tuned(&mut r, pointed)[4], 7, "it reads the beacon");
    // Unset, a read fails the run.
    r.request(ada, unset, "tuned", "read_mark", vec![], false)
        .unwrap();
    r.ticks(4);
    let n = r.notices();
    eprintln!("the unset read: {n:#?}");
    assert_eq!(n.len(), 1, "the unset read failed the run: {n:#?}");
    assert_eq!(tuned(&mut r, unset)[4], 0);
    // A live edit gives a new default.
    r.edit("world.pta", |s| {
        s.replace(
            "    let level = 3
",
            "    let level = 5
",
        )
    });
    r.ticks(4);
    let u = tuned(&mut r, unset);
    eprintln!(
        "the new default: pointed {:?}, unset {u:?}",
        tuned(&mut r, pointed)
    );
    assert_eq!(u[1], 1, "a thing nobody tuned hears the new default: {u:?}");
    assert_eq!(u[3], 5, "and reads it: {u:?}");
    r.server.shutdown().unwrap();
}

#[test]
#[ignore = "not built: a placed-thing setting is declared to the engine as `FromKind`, not `Reference`, so the engine neither protects nor clears what it points at, and a read's failure names the component, not the setting"]
fn a_pointed_at_thing_is_not_despawned_by_code_and_destroyed_clears_the_setting() {
    let mut r = rig();
    let pointed = r.spawn("tuned", 2.0);
    let beacon = r.spawn("beacon", 1.0);
    r.ticks(4);
    let ada = r.ada();
    let id = r.durable(beacon);
    support::set_setting(
        &mut r.server,
        pointed,
        &format!("{MOD}:tuned--settings"),
        1,
        DynScalar::I64(id as i64),
    );
    r.ticks(4);
    // The beacon despawning itself while a setting points at it: refused.
    r.request(ada, beacon, "beacon", "vanish", vec![], false)
        .unwrap();
    r.ticks(4);
    let refused = r.notices();
    let alive = r.alive(beacon);
    eprintln!("the despawn: alive {alive}, {refused:#?}");
    // Destroyed (as an editor deletes it), the setting pointing at it is cleared.
    if alive {
        r.despawn(beacon);
    }
    r.ticks(4);
    let p = tuned(&mut r, pointed);
    r.request(ada, pointed, "tuned", "read_mark", vec![], false)
        .unwrap();
    r.ticks(4);
    let n = r.notices();
    eprintln!("cleared: {p:?}; the cleared read: {n:#?}");
    assert!(alive, "a pointed-at thing isn't despawned by code");
    assert_eq!(refused.len(), 1, "the run failed: {refused:#?}");
    assert_eq!(p[2], 1, "the setting was cleared: {p:?}");
    assert_eq!(n.len(), 2, "{n:#?}");
    assert!(
        n[1].contains("`mark`"),
        "the words name the setting: {n:#?}"
    );
    r.server.shutdown().unwrap();
}

#[test]
fn a_loop_goes_over_the_list_as_it_began_and_a_filter_skips_what_does_not_match() {
    let mut r = rig();
    let sweeper = r.spawn("sweeper", 2.0);
    let mut marks = Vec::new();
    for (i, kind) in ["mark", "lit_mark", "mark", "lit_mark"].iter().enumerate() {
        marks.push(r.spawn(kind, -2.0 - i as f32));
    }
    r.ticks(4);
    let ada = r.ada();
    // [swept, left, lit]
    r.request(ada, sweeper, "sweeper", "count_lit", vec![], false)
        .unwrap();
    r.ticks(4);
    assert_eq!(
        r.ints(sweeper, "sweeper--public"),
        [0, 0, 14],
        "the two marks with a beacon, 7 each; the others skipped"
    );
    r.request(ada, sweeper, "sweeper", "sweep", vec![], false)
        .unwrap();
    r.ticks(4);
    assert_eq!(
        r.ints(sweeper, "sweeper--public"),
        [4, 4, 14],
        "each mark despawned as the loop went, every one visited; the run's own count still sees them"
    );
    for m in marks {
        assert!(!r.alive(m));
    }
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// A rooster's synced part: dawns, dusks, and the day's length in seconds.
fn rooster(r: &mut proofs_e_rig::Rig, e: u64) -> (i64, i64, f64) {
    let b = r.bytes(e, "rooster--public");
    let mut at = 0;
    let dawns = support::int_at(&b, &mut at);
    let dusks = support::int_at(&b, &mut at);
    (dawns, dusks, support::f64_at(&b, &mut at))
}

#[test]
fn dawn_and_dusk_are_heard_only_by_a_worlds_components_and_the_day_is_its_declared_length() {
    let mut r = rig();
    let carrier = r.world_carrier();
    let bird = r.spawn("rooster", 2.0);
    r.ticks(4);
    // The test world has no day of its own: give it one, of twenty minutes, on the
    // equator with no tilt (the sun rises at a quarter of the day, sets at three).
    r.server
        .with_world(|world| {
            world.insert_resource(manifold_engine::world::PlanetParams {
                axial_tilt_deg: 0.0,
                year_length_days: 365,
                day_length_secs: 1200.0,
                latitude_deg: 0.0,
                gravitational_parameter: 3.986e14,
                planet_radius_km: 6371.0,
            });
            if !world.contains_resource::<manifold_engine::world::WorldSun>() {
                world.insert_resource(manifold_engine::world::WorldSun::default());
            }
        })
        .unwrap();
    // Before dawn, after it, before dusk, after it.
    for fraction in [0.2f64, 0.3, 0.7, 0.8] {
        r.server
            .with_world(move |world| {
                if world.contains_resource::<manifold_engine::world::WorldClock>() {
                    let clock = world.resource_mut::<manifold_engine::world::WorldClock>();
                    clock.days_since_epoch = clock.days_since_epoch.floor() + fraction;
                }
                if world.contains_resource::<manifold_server_state::world_time::WorldTime>() {
                    world
                        .resource_mut::<manifold_server_state::world_time::WorldTime>()
                        .time_of_day = fraction as f32;
                }
            })
            .unwrap();
        r.ticks(2);
    }
    let world_bird = rooster(&mut r, carrier);
    let placed_bird = rooster(&mut r, bird);
    eprintln!("the world's {world_bird:?}, the placed one's {placed_bird:?}");
    assert_eq!(
        (world_bird.0, world_bird.1),
        (1, 1),
        "the world's rooster heard dawn and dusk"
    );
    assert_eq!(
        (placed_bird.0, placed_bird.1),
        (0, 0),
        "the same component on an entity heard neither"
    );
    // The day's length under a time scale of 10: the planet's, not divided.
    r.server
        .with_world(|world| {
            world.insert_resource(manifold_engine::sim::TimeScale(10.0));
        })
        .unwrap();
    r.ticks(2);
    let ada = r.ada();
    r.request(ada, carrier, "rooster", "read_day", vec![], false)
        .unwrap();
    r.ticks(4);
    let read = rooster(&mut r, carrier);
    assert_eq!(read.2, 1200.0, "the declared day: {read:?}");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_stat_key_the_game_lacks_fails_the_run() {
    let mut r = rig();
    let g = r.spawn("gauge", 2.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, g, "gauge", "ask", vec![], false).unwrap();
    r.ticks(4);
    let n = r.notices();
    eprintln!("{n:#?}");
    assert_eq!(n.len(), 1, "the run failed: {n:#?}");
    assert!(n[0].contains("no stat of that key"), "{n:#?}");
    assert_eq!(r.ints(g, "gauge--public")[0], 0, "and was undone");
    r.server.shutdown().unwrap();
}

#[test]
fn an_acts_function_is_undone_with_its_callers_run() {
    let mut r = rig();
    let g = r.spawn("giver", 2.0);
    r.ticks(4);
    let ada = r.ada();
    let beacons = |r: &mut proofs_e_rig::Rig| {
        let census = r.server.census().unwrap();
        eprintln!("census: {census:?}");
        census.get(&format!("{MOD}:beacon")).copied().unwrap_or(0)
    };
    r.request(ada, g, "giver", "give", int(1), false).unwrap();
    r.ticks(4);
    let n = r.notices();
    assert_eq!(n.len(), 1, "the caller's run failed: {n:#?}");
    assert!(n[0].contains("world.pta:119"), "after the gift: {n:#?}");
    assert_eq!(beacons(&mut r), 0, "the gift's spawn was undone with it");
    assert_eq!(r.ints(g, "giver--public"), [0]);
    r.request(ada, g, "giver", "give", int(0), false).unwrap();
    r.ticks(4);
    assert_eq!(beacons(&mut r), 1, "the gift spawned a beacon");
    assert_eq!(r.ints(g, "giver--public"), [1]);
    assert_eq!(r.notices().len(), 1, "{:#?}", r.notices());
    r.server.shutdown().unwrap();
}
