//! Rung 9 (the tower defense), end to end.
//!
//! - `the_engines_follower_walks_a_placed_path`: what the rung stands on, with no
//!   Patina in it yet. In the headless session these tests run in, an agent that is
//!   only data (a body that can walk, the engine's `manifold-nav:path-follower`)
//!   walks a placed path (`manifold-nav:path`) when it is told to, its progress
//!   goes from 0 to 1, and it stops at the end. `PathFollower` in the example is
//!   this component.
//! - `what_idle_paused_calls_cost_a_tick`: a timer is a paused call for each
//!   component that has one, so a world of towers is a world of paused calls. What
//!   a tick costs with 100 and with 1,000 of them waiting and none due, against the
//!   same world with none. Printed for the report; the host's side only, since the
//!   mod is not called on such a tick.

mod support;

use manifold_ecs::Entity;
use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack};

const PACK: &str = "patina-towers-pack";

/// The data an agent needs to walk: how it moves, what it fits through, and the
/// layer it occupies. A small walker, as the engine's own test mods have one.
fn walker_data(dir: &std::path::Path) {
    support::write(
        dir,
        "data/locomotion/walker.ron",
        &format!(
            r#"LocomotionProfile(
    id: "{PACK}:walker",
    class: "{PACK}:walker_small",
    body: (width: 0.6, height: 0.7),
    speed: (walk: 3.0, sprint: 6.0, swim: 1.2, climb: 0.0),
    step: 0.5,
    jump: 1.1,
    max_drop: 3,
    gap_jump: Auto,
    turn_rate_deg_per_s: 540.0,
    arrive_radius: 1.0,
    strafe: false,
    can_swim: true,
    malus: {{
        Water: 8,
        WaterShallow: 2,
        HazardFluid: Impassable,
        DoorClosed: Impassable,
    }},
    drop_malus: (free_blocks: 3, per_block: 12),
    search: (follow_range: 32),
    avoidance: Separation,
    knockback: (lock_ticks: 8, carry_decay_ground: 12.0, carry_decay_air: 0.5, carry_max: 80.0),
    mass_kg: 80.0,
    impact: (landing: 10.0, wall: 10.0, struck: 4.0),
    terminal_velocity: 30.0,
    stride: 1.8,
)
"#
        ),
    );
    support::write(
        dir,
        "data/nav_classes/walker.ron",
        &format!(
            r#"NavClass(
    id: "{PACK}:walker_small",
    width: 0.98,
    height: 0.98,
    medium: Walk(step: 0.5, jump: 1.0, max_drop: 3, gap: 1, can_swim: true, can_climb: true),
)
"#
        ),
    );
    support::write(
        dir,
        "data/spatial-layers/creature.ron",
        &format!("SpatialLayer(id: \"{PACK}:creature\")\n"),
    );
}

/// An archetype of the pack that walks: the engine's parts an agent has, the
/// follower at `speed`, then `parts`.
fn walker(name: &str, speed: f32, parts: &[&str]) -> (String, String) {
    let mut listed = String::new();
    for p in parts {
        listed.push_str(&format!("        \"{p}\": (),\n"));
    }
    (
        format!("data/archetypes/{name}.ron"),
        format!(
            r#"Archetype(id: "{PACK}:{name}", persistence: Session,
    spatial_layers: ["{PACK}:creature"],
    components: {{
        "manifold-sim:position": (), "manifold-sim:velocity": (), "manifold-sim:yaw": (),
        "manifold-sim:pitch": (), "manifold-sim:motion-mode": (),
        "manifold-nav:locomotion": (profile: "{PACK}:walker"),
        "manifold-nav:path-follower": (speed: {speed:?}),
{listed}    }})
"#
        ),
    )
}

/// A placed path of the pack: its points, in metres from where it is put.
fn road(name: &str, points: &[(f32, f32, f32)]) -> (String, String) {
    let points: Vec<String> = points
        .iter()
        .map(|(x, y, z)| format!("({x:?}, {y:?}, {z:?})"))
        .collect();
    (
        format!("data/archetypes/{name}.ron"),
        format!(
            r#"Archetype(id: "{PACK}:{name}", persistence: Saved,
    components: {{
        "manifold-sim:position": (),
        "manifold-nav:path": (points: [{}]),
    }})
"#,
            points.join(", ")
        ),
    )
}

fn progress(server: &mut Server, agent: u64) -> Option<f32> {
    server
        .with_world(move |world| {
            manifold_server_state::nav::path::progress(world, Entity::from_bits(agent).unwrap())
        })
        .unwrap()
}

#[test]
fn the_engines_follower_walks_a_placed_path() {
    let tmp = tempfile::tempdir().unwrap();
    // Any mod will do to boot a session; the counter is the smallest.
    let dir = tmp.path().join("patina-counter");
    copy_sources("patina-counter", &dir);
    Session::open(&dir, &[])
        .build()
        .expect("the counter compiles");
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[], true);
    walker_data(&pack);
    for (rel, text) in [
        walker("goblin", 3.0, &[]),
        road("road", &[(0.0, 0.0, 0.0), (6.0, 0.0, 0.0), (6.0, 0.0, 4.0)]),
    ] {
        support::write(&pack, &rel, &text);
    }
    let booted = ModTest::at(&dir)
        .with_dev_mod(&pack)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(&format!("{PACK}:floor")),
        )
        .expect("a development session");
    // A player, so the ground around them is loaded.
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = server
            .with_world(|world| {
                let found = world
                    .hecs_ref()
                    .query::<&manifold_server_state::ControlledBy>()
                    .iter()
                    .map(|(e, _)| Entity(e).to_bits())
                    .next();
                found
            })
            .unwrap();
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    server.step(40).unwrap();
    let at = support::position(&mut server, body);
    eprintln!("the player stands at {at:?}");

    let from = at + glam::Vec3::new(2.0, 0.0, 2.0);
    let road = support::spawn(&mut server, &format!("{PACK}:road"), from);
    let goblin = support::spawn(&mut server, &format!("{PACK}:goblin"), from);
    server.step(2).unwrap();
    assert_eq!(
        progress(&mut server, goblin),
        None,
        "a follower that was never told to follow has no progress"
    );

    // Told to follow, as `brain.follow-path` tells it.
    server
        .with_world(move |world| {
            manifold_server_state::nav::path::start(
                world,
                Entity::from_bits(goblin).unwrap(),
                Entity::from_bits(road).unwrap(),
                None,
            )
            .map_err(|e| format!("{e:?}"))
        })
        .unwrap()
        .expect("the follower starts");

    // 10 m at 3 m/s is about 135 ticks at 40 a second; give it three times that.
    let rate = support::tick_rate(&mut server);
    let mut seen = Vec::new();
    let mut arrived = None;
    for tick in 1..=(rate * 10) {
        server.step(1).unwrap();
        let p = progress(&mut server, goblin).expect("it has a path now");
        if tick % 20 == 0 {
            seen.push(p);
        }
        if p >= 1.0 {
            arrived = Some(tick);
            break;
        }
    }
    let end = support::position(&mut server, goblin);
    eprintln!(
        "progress every 20 ticks: {seen:?}; arrived after {arrived:?} ticks at {end:?} (the path ends at {:?})",
        from + glam::Vec3::new(6.0, 0.0, 4.0)
    );
    let warnings: Vec<String> = server
        .warnings()
        .iter()
        .map(|w| format!("{w:?}"))
        .filter(|w| w.contains("path") || w.contains("nav"))
        .collect();
    assert!(warnings.is_empty(), "{warnings:#?}");
    assert!(
        seen.windows(2).all(|w| w[1] >= w[0]),
        "progress only goes up: {seen:?}"
    );
    assert!(
        seen.first().is_some_and(|p| *p > 0.0 && *p < 1.0),
        "it is part of the way after 20 ticks: {seen:?}"
    );
    let arrived = arrived.expect("it arrives");
    assert!(arrived < rate * 6, "it took {arrived} ticks");
    let to = from + glam::Vec3::new(6.0, 0.0, 4.0);
    assert!(
        (end.x - to.x).abs() < 1.0 && (end.z - to.z).abs() < 1.0,
        "it stands at the path's end: {end:?} against {to:?}"
    );
    server.shutdown().unwrap();
}

/// The server's ticks, timed: the mean of `ticks` of them, in microseconds.
fn tick_us(server: &mut Server, ticks: u32) -> f64 {
    let started = std::time::Instant::now();
    server.step(ticks).unwrap();
    started.elapsed().as_secs_f64() * 1e6 / f64::from(ticks)
}

#[test]
fn what_idle_paused_calls_cost_a_tick() {
    const MOD: &str = "patina-towers";
    const ALL: usize = 1_000;
    let profile = if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    };
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    Session::open(&dir, &[])
        .build()
        .unwrap_or_else(|e| panic!("the towers compile: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[], true);
    support::write(
        &pack,
        "data/archetypes/sleeper.ron",
        &format!(
            "Archetype(id: \"{PACK}:sleeper\", persistence: Saved,
    components: {{
        \"manifold-sim:position\": (),
        \"{MOD}:sleeper\": (),
    }})
"
        ),
    );
    let booted = ModTest::at(&dir)
        .with_dev_mod(&pack)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(&format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = server
            .with_world(|world| {
                let found = world
                    .hecs_ref()
                    .query::<&manifold_server_state::ControlledBy>()
                    .iter()
                    .map(|(e, _)| Entity(e).to_bits())
                    .next();
                found
            })
            .unwrap();
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    server.step(40).unwrap();
    let at = support::position(&mut server, body);

    // A thousand sleepers, awake: the world the others are measured against.
    let sleepers: Vec<u64> = (0..ALL)
        .map(|i| {
            let (x, z) = ((i % 40) as f32 * 0.5, (i / 40) as f32 * 0.5);
            support::spawn(
                &mut server,
                &format!("{PACK}:sleeper"),
                at + glam::Vec3::new(2.0 + x, 0.0, 2.0 + z),
            )
        })
        .collect();
    server.step(40).unwrap();
    assert_eq!(support::tasks(&mut server, MOD).len(), 0);
    // Each figure is the least of five runs of 200 ticks: what the tick costs when
    // nothing else on the machine is in its way.
    let mut measure = |server: &mut Server| {
        (0..5)
            .map(|_| tick_us(server, 200))
            .fold(f64::INFINITY, f64::min)
    };
    let none = measure(&mut server);

    let mut asleep = 0;
    let mut figures = Vec::new();
    for upto in [100, ALL] {
        // Twenty-five a tick, so no inbox fills.
        while asleep < upto {
            for s in &sleepers[asleep..(asleep + 25).min(upto)] {
                support::use_entity(&mut server, body, *s);
            }
            asleep = (asleep + 25).min(upto);
            server.step(1).unwrap();
        }
        server.step(10).unwrap();
        assert_eq!(support::tasks(&mut server, MOD).len(), upto);
        figures.push((upto, measure(&mut server)));
    }
    assert!(
        support::problems(&mut server).is_empty(),
        "{:#?}",
        support::notices(&mut server)
    );
    eprintln!("[{profile}] a tick with {ALL} entities of the mod and no paused call: {none:.1} us");
    for (n, us) in figures {
        eprintln!(
            "[{profile}] a tick with {n} paused calls waiting and none due: {us:.1} us, {:.1} us more, {:.0} ns for each",
            us - none,
            (us - none) * 1000.0 / n as f64
        );
    }
    server.shutdown().unwrap();
}
