//! Rung 9 (the tower defense), end to end: `examples/scripts/04-tower-defense` as
//! `tests/mods/patina-towers` has it (the example's three scripts with the mod's own
//! keys; the base library's Health, Button and CoinPurse standing in as Patina; its
//! PathFollower the engine's own), in a headless session.
//!
//! - `the_engines_follower_walks_a_placed_path`: what the rung stands on, with no
//!   Patina in it. An agent that is only data (a body that can walk, the engine's
//!   `manifold-nav:path-follower`) walks a placed path (`manifold-nav:path`) when it
//!   is told to; its progress goes from 0 to 1 and it stops at the end.
//! - `what_idle_paused_calls_cost_a_tick`: a timer is a paused call for each
//!   component that has one, so a world of towers is a world of paused calls. What
//!   a tick costs with 100 and with 1,000 of them waiting and none due, against the
//!   same world with none. Printed for the report; the host's side only, since the
//!   mod is not called on such a tick.
//! - `a_tower_shoots_what_is_in_range`: a tower and goblins. On its timer the tower
//!   finds what is near, picks one, and hurts it; a goblin with nothing left says
//!   who ended it, and is removed; one out of range is never touched.

mod support;

use manifold_ecs::Entity;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, repo};

const MOD: &str = "patina-towers";
const PACK: &str = "patina-towers-pack";
const HEALTH: &str = "patina-towers:health--public";

/// A session with the towers' mod, a floor, and one player on it.
struct Rig {
    server: Server,
    #[allow(dead_code)]
    ada: Client,
    /// The player's body, and where it stands.
    body: u64,
    at: glam::Vec3,
    #[allow(dead_code)]
    towers: Session,
    _tmp: tempfile::TempDir,
}

/// Build the towers' mod and serve it, with `extra` archetypes of the test's own
/// (path in the pack, text).
fn rig(extra: &[(String, String)]) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let content = repo().join("tests/mods/test-patina");
    let mut towers = Session::open(&dir, std::slice::from_ref(&content));
    let built = towers
        .build()
        .unwrap_or_else(|e| panic!("the towers compile: {e:#?}"));
    eprintln!(
        "a full build of {MOD} took {} ms; the component is {} bytes",
        built.took.as_millis(),
        built.size
    );
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[], true);
    for (rel, text) in extra {
        support::write(&pack, rel, text);
    }
    let booted = ModTest::at(&dir)
        .with_dev_mod(&content)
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
    Rig {
        server,
        ada,
        body,
        at,
        towers,
        _tmp: tmp,
    }
}

impl Rig {
    /// Spawn the mod's `name`, `x` metres to the player's side and `z` ahead.
    fn put(&mut self, name: &str, x: f32, z: f32) -> u64 {
        support::spawn(
            &mut self.server,
            &format!("{MOD}:{name}"),
            self.at + glam::Vec3::new(x, 0.0, z),
        )
    }

    /// What is left of an enemy's health, or none when the enemy is gone.
    fn health(&mut self, enemy: u64) -> Option<i64> {
        support::part_or_none(&mut self.server, enemy, HEALTH).map(|b| support::int_at(&b, &mut 0))
    }

    fn no_problems(&mut self) {
        assert!(
            support::problems(&mut self.server).is_empty(),
            "{:#?}",
            support::notices(&mut self.server)
        );
    }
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
    let mut r = rig(&[]);
    let from = r.at + glam::Vec3::new(2.0, 0.0, 2.0);
    let road = r.put("road", 2.0, 2.0);
    let goblin = r.put("goblin", 2.0, 2.0);
    r.server.step(2).unwrap();
    assert_eq!(
        progress(&mut r.server, goblin),
        None,
        "a follower that was never told to follow has no progress"
    );

    // Told to follow, as `brain.follow-path` tells it.
    r.server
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
    let rate = support::tick_rate(&mut r.server);
    let mut seen = Vec::new();
    let mut arrived = None;
    for tick in 1..=(rate * 10) {
        r.server.step(1).unwrap();
        let p = progress(&mut r.server, goblin).expect("it has a path now");
        if tick % 20 == 0 {
            seen.push(p);
        }
        if p >= 1.0 {
            arrived = Some(tick);
            break;
        }
    }
    let end = support::position(&mut r.server, goblin);
    let to = from + glam::Vec3::new(6.0, 0.0, 4.0);
    eprintln!(
        "progress every 20 ticks: {seen:?}; arrived after {arrived:?} ticks at {end:?} (the path ends at {to:?})"
    );
    let warnings: Vec<String> = r
        .server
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
    assert!(
        (end.x - to.x).abs() < 1.0 && (end.z - to.z).abs() < 1.0,
        "it stands at the path's end: {end:?} against {to:?}"
    );
    r.server.shutdown().unwrap();
}

/// The server's ticks, timed: the mean of `ticks` of them, in microseconds.
fn tick_us(server: &mut Server, ticks: u32) -> f64 {
    let started = std::time::Instant::now();
    server.step(ticks).unwrap();
    started.elapsed().as_secs_f64() * 1e6 / f64::from(ticks)
}

#[test]
fn what_idle_paused_calls_cost_a_tick() {
    const ALL: usize = 1_000;
    let profile = if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    };
    let mut r = rig(&[(
        "data/archetypes/sleeper.ron".to_string(),
        format!(
            "Archetype(id: \"{PACK}:sleeper\", persistence: Saved,\n    components: {{\n        \"manifold-sim:position\": (),\n        \"{MOD}:sleeper\": (),\n    }})\n"
        ),
    )]);
    let (at, body) = (r.at, r.body);
    let server = &mut r.server;

    // A thousand sleepers, awake: the world the others are measured against.
    let sleepers: Vec<u64> = (0..ALL)
        .map(|i| {
            let (x, z) = ((i % 40) as f32 * 0.5, (i / 40) as f32 * 0.5);
            support::spawn(
                server,
                &format!("{PACK}:sleeper"),
                at + glam::Vec3::new(2.0 + x, 0.0, 2.0 + z),
            )
        })
        .collect();
    server.step(40).unwrap();
    assert_eq!(support::tasks(server, MOD).len(), 0);
    // Each figure is the least of five runs of 200 ticks: what the tick costs when
    // nothing else on the machine is in its way.
    let measure = |server: &mut Server| {
        (0..5)
            .map(|_| tick_us(server, 200))
            .fold(f64::INFINITY, f64::min)
    };
    let none = measure(server);

    let mut asleep = 0;
    let mut figures = Vec::new();
    for upto in [100, ALL] {
        // Twenty-five a tick, so no inbox fills.
        while asleep < upto {
            for s in &sleepers[asleep..(asleep + 25).min(upto)] {
                support::use_entity(server, body, *s);
            }
            asleep = (asleep + 25).min(upto);
            server.step(1).unwrap();
        }
        server.step(10).unwrap();
        assert_eq!(support::tasks(server, MOD).len(), upto);
        figures.push((upto, measure(server)));
    }
    assert!(
        support::problems(server).is_empty(),
        "{:#?}",
        support::notices(server)
    );
    eprintln!("[{profile}] a tick with {ALL} entities of the mod and no paused call: {none:.1} us");
    for (n, us) in figures {
        eprintln!(
            "[{profile}] a tick with {n} paused calls waiting and none due: {us:.1} us, {:.1} us more, {:.0} ns for each",
            us - none,
            (us - none) * 1000.0 / n as f64
        );
    }
    r.server.shutdown().unwrap();
}

#[test]
fn a_tower_shoots_what_is_in_range() {
    let mut r = rig(&[]);
    // Two goblins near where the tower will be (2 m and 5 m off) and one far out of
    // its 12 m.
    let near = r.put("goblin", 4.0, 2.0);
    let further = r.put("goblin", 7.0, 2.0);
    let far = r.put("goblin", 2.0, 40.0);
    r.server.step(2).unwrap();
    assert_eq!(
        [r.health(near), r.health(further), r.health(far)],
        [Some(10), Some(10), Some(10)]
    );
    r.put("tower", 2.0, 2.0);

    // The tower fires twice a second: every 20 ticks at 40 a second, its first shot
    // at a point of its own inside the first 20. With no enemy on a path, none is
    // further along than another, so `first` takes the earliest of what was found:
    // the nearest. Five a shot.
    let rate = support::tick_rate(&mut r.server);
    let interval = rate / 2;
    let mut shots: Vec<(u32, Option<i64>, Option<i64>)> = Vec::new();
    let mut last = (r.health(near), r.health(further));
    for tick in 1..=(interval * 7) {
        r.server.step(1).unwrap();
        let now = (r.health(near), r.health(further));
        if now != last {
            shots.push((tick, now.0, now.1));
            last = now;
        }
    }
    eprintln!("each change of the two goblins' health, by tick: {shots:?}");
    r.no_problems();
    let healths: Vec<(Option<i64>, Option<i64>)> = shots.iter().map(|s| (s.1, s.2)).collect();
    assert_eq!(
        healths,
        [
            // The nearer one, twice; then it is gone, and the next takes two.
            (Some(5), Some(10)),
            (None, Some(10)),
            (None, Some(5)),
            (None, None),
        ],
        "{shots:?}"
    );
    // The first shot inside the first interval (with the ticks it takes the timer
    // to start), and one interval between shots after it.
    assert!(shots[0].0 <= interval + 4, "{shots:?}");
    for pair in shots.windows(2) {
        assert_eq!(pair[1].0 - pair[0].0, interval, "{shots:?}");
    }
    assert!(!support::alive(&mut r.server, near));
    assert!(!support::alive(&mut r.server, further));
    assert_eq!(r.health(far), Some(10), "out of range, never touched");
    assert!(support::alive(&mut r.server, far));
    r.server.shutdown().unwrap();
}
