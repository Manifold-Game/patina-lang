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
//! - `a_wave_runs`: the lever starts the waves. Each wave's goblins are spawned
//!   0.6 s apart at the marker and told to follow the road (a call held until each
//!   exists); they walk it by the engine's follower, and each that arrives costs a
//!   life and is removed. The next wave waits for an empty field, then ten seconds;
//!   after the last, the waves are over.
//! - `an_entity_kept_is_found_again`: what a paused call and a var keep of an
//!   entity is its lasting id. The world is saved and the server started again,
//!   where the same entity has another handle; the call goes on and reaches it, and
//!   so does the var. (Before rung 9 a paused call kept the handle too, and used
//!   it.) It also pins what this engine's save loses: the paused calls of an
//!   entity spawned from an archetype.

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
    tmp: tempfile::TempDir,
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
    let (server, ada, body, at) = serve(tmp.path());
    Rig {
        server,
        ada,
        body,
        at,
        towers,
        tmp,
    }
}

/// Serve the mod built under `tmp`, its world saved under it too, and join a
/// player: the server, the player, their body and where it stands.
fn serve(tmp: &std::path::Path) -> (Server, Client, u64, glam::Vec3) {
    // The base library's `base:title` style stands in, for what the waves tell
    // the world.
    let booted = ModTest::at(tmp.join(MOD))
        .with_dev_mod(repo().join("tests/mods/test-patina"))
        .with_dev_mod(repo().join("tests/mods/base-standins"))
        .with_dev_mod(tmp.join(PACK))
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.join("saves"))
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
    (server, ada, body, at)
}

impl Rig {
    /// Save the world, stop the server and start it again on the save.
    fn restart(self) -> Rig {
        let Rig {
            server,
            ada,
            towers,
            tmp,
            ..
        } = self;
        drop(ada);
        server.shutdown().unwrap();
        let (server, ada, body, at) = serve(tmp.path());
        Rig {
            server,
            ada,
            body,
            at,
            towers,
            tmp,
        }
    }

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
    // A walker of the test's own: the mod's goblin without its scripts.
    let mut r = rig(&[(
        "data/archetypes/walker.ron".to_string(),
        format!(
            r#"Archetype(id: "{PACK}:walker", persistence: Session,
    spatial_layers: ["{MOD}:creature"],
    components: {{
        "manifold-sim:position": (), "manifold-sim:velocity": (), "manifold-sim:yaw": (),
        "manifold-sim:pitch": (), "manifold-sim:motion-mode": (),
        "manifold-nav:locomotion": (profile: "{MOD}:walker"),
        "manifold-nav:path-follower": (speed: 3.0),
    }})
"#
        ),
    )]);
    let from = r.at + glam::Vec3::new(2.0, 0.0, 2.0);
    let road = r.put("road", 2.0, 2.0);
    let goblin = support::spawn(&mut r.server, &format!("{PACK}:walker"), from);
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
            // The nearer one, twice: with nothing left it says who ended it, and
            // the tick after it is gone. Then the next, the same.
            (Some(5), Some(10)),
            (Some(0), Some(10)),
            (None, Some(10)),
            (None, Some(5)),
            (None, Some(0)),
            (None, None),
        ],
        "{shots:?}"
    );
    // The first shot inside the first interval (with the ticks it takes the timer
    // to start), and one interval between shots after it.
    let hits: Vec<u32> = [0, 1, 3, 4].iter().map(|i| shots[*i].0).collect();
    assert!(hits[0] <= interval + 4, "{shots:?}");
    for pair in hits.windows(2) {
        assert_eq!(pair[1] - pair[0], interval, "{shots:?}");
    }
    // Each is gone the tick after its last hit.
    assert_eq!(shots[2].0, shots[1].0 + 1, "{shots:?}");
    assert_eq!(shots[5].0, shots[4].0 + 1, "{shots:?}");
    assert!(!support::alive(&mut r.server, near));
    assert!(!support::alive(&mut r.server, further));
    assert_eq!(r.health(far), Some(10), "out of range, never touched");
    assert!(support::alive(&mut r.server, far));
    r.server.shutdown().unwrap();
}

const WAVES: &str = "patina-towers:waves--public";
const WAVES_SETTINGS: &str = "patina-towers:waves--settings";

/// The entity carrying part `key` (the world's carrier, for a world component).
fn carrying(server: &mut Server, key: &'static str) -> Option<u64> {
    server
        .with_world(move |world| {
            let id = patina_manifold::decls::type_id(key);
            let mut found = None;
            for (e, c) in world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
            {
                if c.get_bytes(id).is_some() {
                    found = Some(Entity(e).to_bits());
                }
            }
            found
        })
        .unwrap()
}

/// How many live entities carry part `key`.
fn count(server: &mut Server, key: &'static str) -> usize {
    server
        .with_world(move |world| {
            let id = patina_manifold::decls::type_id(key);
            world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
                .filter(|(_, c)| c.get_bytes(id).is_some())
                .count()
        })
        .unwrap()
}

/// The waves' synced state: playing, the wave, the lives left.
fn waves(server: &mut Server, carrier: u64) -> (bool, i64, i64) {
    let b = support::part(server, carrier, WAVES);
    let mut at = 1;
    let wave = support::int_at(&b, &mut at);
    let lives = support::int_at(&b, &mut at);
    (b[0] != 0, wave, lives)
}

#[test]
fn a_wave_runs() {
    use manifold_engine::dyn_value::DynScalar;
    let mut r = rig(&[]);
    let carrier = carrying(&mut r.server, "patina-towers:waves").expect("the world's carrier");
    // The cave mouth, the road from it, and the lever.
    let marker = r.put("marker", 2.0, 2.0);
    let road = r.put("road", 2.0, 2.0);
    let lever = r.put("lever", -2.0, 0.0);
    r.server.step(2).unwrap();
    // The waves' settings, as an editor sets them: the three placed things, and
    // two waves, to keep the test short. (The fields are in the order the script
    // declares them.)
    for (field, thing) in [(0u16, marker), (1, road), (2, lever)] {
        let id = support::durable(&mut r.server, thing);
        support::set_setting(
            &mut r.server,
            carrier,
            WAVES_SETTINGS,
            field,
            DynScalar::I64(id as i64),
        );
    }
    support::set_setting(&mut r.server, carrier, WAVES_SETTINGS, 5, DynScalar::I64(2));
    r.server.step(2).unwrap();
    assert_eq!(waves(&mut r.server, carrier), (false, 0, 0));

    // The lever. Its press is heard a tick later, and the run is a task that starts
    // the tick after that.
    support::use_entity(&mut r.server, r.body, lever);
    r.server.step(4).unwrap();
    r.no_problems();
    assert_eq!(waves(&mut r.server, carrier), (true, 1, 20), "wave 1 began");

    // Wave 1: 5 + 2 goblins, one every 0.6 s (24 ticks). Each walks the ten metres
    // of the road at 3 m/s and costs a life when it arrives.
    let rate = support::tick_rate(&mut r.server);
    let mut most = 0;
    let mut seen: Vec<(u32, usize, (bool, i64, i64))> = Vec::new();
    let mut last = (usize::MAX, (false, 0, 0));
    let mut second_wave_at = None;
    let mut over_at = None;
    for tick in 1..=(rate * 60) {
        r.server.step(1).unwrap();
        let now = (
            count(&mut r.server, "patina-towers:enemy"),
            waves(&mut r.server, carrier),
        );
        most = most.max(now.0);
        if now != last {
            seen.push((tick, now.0, now.1));
            last = now;
        }
        if now.1.1 == 2 && second_wave_at.is_none() {
            second_wave_at = Some(tick);
        }
        if !now.1.0 {
            over_at = Some(tick);
            break;
        }
    }
    eprintln!("each change of (enemies alive, (playing, wave, lives)), by tick:");
    for s in &seen {
        eprintln!("  {s:?}");
    }
    r.no_problems();
    let over_at = over_at.expect("the waves end");
    let second_wave_at = second_wave_at.expect("a second wave");
    // Seven lives went in wave 1 and nine in wave 2.
    assert_eq!(waves(&mut r.server, carrier), (false, 2, 20 - 7 - 9));
    assert_eq!(count(&mut r.server, "patina-towers:enemy"), 0);
    assert!(most >= 3, "several were on the road at once: {most}");
    // The second wave began ten seconds after the first one's last goblin was gone.
    let cleared = seen
        .iter()
        .rev()
        .find(|s| s.0 < second_wave_at && s.1 == 0)
        .map(|s| s.0)
        .expect("the field was empty before wave 2");
    let waited = second_wave_at - cleared;
    assert!(
        (rate * 10..=rate * 10 + 3).contains(&waited),
        "wave 2 began {waited} ticks after the field was empty"
    );
    eprintln!("wave 2 began at tick {second_wave_at}; it was over at tick {over_at}");
    r.server.shutdown().unwrap();
}

/// The entity with lasting id `id`, as this session knows it.
fn by_id(server: &mut Server, id: u64) -> Option<u64> {
    server
        .with_world(move |world| {
            manifold_engine::entity_identity::resolve(world, id).map(|e| e.to_bits())
        })
        .unwrap()
}

/// How many paused calls `entity` owns, as the engine holds them.
fn paused_calls(server: &mut Server, entity: u64) -> usize {
    server
        .with_world(move |world| {
            world
                .hecs_ref()
                .get::<&manifold_server_state::guest_tasks::GuestTasks>(
                    Entity::from_bits(entity).unwrap().0,
                )
                .map_or(0, |t| t.tasks.len())
        })
        .unwrap()
}

#[test]
fn an_entity_kept_is_found_again() {
    use manifold_engine::dyn_value::DynScalar;
    const KEEPER_HITS: &str = "patina-towers:keeper--public";
    const WATCH_HITS: &str = "patina-towers:watch--public";
    // Things that are not saved come first, so the dummy's handle in this session
    // is not the one it gets when the world is loaded without them.
    let mut r = rig(&[(
        "data/archetypes/ghost.ron".to_string(),
        format!(
            r#"Archetype(id: "{PACK}:ghost", persistence: Session,
    components: {{ "manifold-sim:position": () }})
"#
        ),
    )]);
    for i in 0..5 {
        let at = r.at + glam::Vec3::new(12.0 + i as f32, 0.0, 12.0);
        support::spawn(&mut r.server, &format!("{PACK}:ghost"), at);
    }
    let dummy = r.put("dummy", 3.0, 0.0);
    let keeper = r.put("keeper", 0.0, 2.0);
    let lever = r.put("lever", -3.0, 0.0);
    r.server.step(2).unwrap();
    let carrier = carrying(&mut r.server, "patina-towers:watch").expect("the world's carrier");
    let lever_id = support::durable(&mut r.server, lever);
    support::set_setting(
        &mut r.server,
        carrier,
        "patina-towers:watch--settings",
        0,
        DynScalar::I64(lever_id as i64),
    );
    r.server.step(2).unwrap();
    let (dummy_id, keeper_id) = (
        support::durable(&mut r.server, dummy),
        support::durable(&mut r.server, keeper),
    );
    let hits = |server: &mut Server, entity: u64, key: &str| {
        support::int_at(&support::part(server, entity, key), &mut 0)
    };

    // The keeper's first use: the dummy is kept in its var, and a call that will
    // hurt the dummy three seconds on is paused with it. The lever: the same call,
    // paused on the world's carrier.
    support::use_entity(&mut r.server, r.body, keeper);
    support::use_entity(&mut r.server, r.body, lever);
    r.server.step(10).unwrap();
    r.no_problems();
    assert_eq!(r.health(dummy), Some(10));
    assert_eq!(
        (
            paused_calls(&mut r.server, keeper),
            paused_calls(&mut r.server, carrier)
        ),
        (1, 1),
        "a paused call on the keeper and one on the carrier"
    );

    // Saved, stopped, started again: the same entities, by their lasting ids, with
    // other handles.
    let mut r = r.restart();
    let now = by_id(&mut r.server, dummy_id).expect("the dummy was saved");
    let keeper = by_id(&mut r.server, keeper_id).expect("the keeper was saved");
    let carrier = carrying(&mut r.server, "patina-towers:watch").expect("the world's carrier");
    assert_ne!(now, dummy, "the test wants the dummy's handle to have changed");
    assert_eq!(r.health(now), Some(10));

    // TODAY (engine `5936417bc`): a save keeps the paused calls of the world's
    // carrier and loses those of an entity spawned from an archetype (it is saved
    // as its archetype and what differs from it, among the components an archetype
    // can hold, and `manifold:guest-tasks` is not one). When the engine saves them,
    // the first number is 1, and the keeper's call hurts the dummy too: 8 below,
    // and 1 more hit on the keeper.
    assert_eq!(
        (
            paused_calls(&mut r.server, keeper),
            paused_calls(&mut r.server, carrier)
        ),
        (0, 1),
        "the paused calls the save kept"
    );

    // The carrier's paused call goes on and hurts the dummy it kept: the frame
    // holds the dummy's lasting id, and the handle is this session's.
    let rate = support::tick_rate(&mut r.server);
    r.server.step(rate * 4).unwrap();
    r.no_problems();
    assert_eq!(
        (r.health(now), hits(&mut r.server, carrier, WATCH_HITS)),
        (Some(9), 1),
        "the paused call reached the entity it kept"
    );
    assert_eq!(hits(&mut r.server, keeper, KEEPER_HITS), 0);

    // And the keeper's var still holds the dummy.
    support::use_entity(&mut r.server, r.body, keeper);
    r.server.step(4).unwrap();
    r.no_problems();
    assert_eq!(
        (r.health(now), hits(&mut r.server, keeper, KEEPER_HITS)),
        (Some(7), 10),
        "the var reached the entity it kept"
    );
    r.server.shutdown().unwrap();
}

/// TODAY (engine `5936417bc`): a tower's timer does not survive a save and a
/// restart. A timer is a paused call its tower owns, and this engine's save loses
/// the paused calls of an entity spawned from an archetype (see
/// `an_entity_kept_is_found_again`). The tower's own state is saved, with the name
/// of the call that is gone, so nothing starts the timer again. When the engine
/// saves those calls, the two marked lines below change: the tower still has its
/// call, and it goes on shooting.
#[test]
fn a_towers_timer_after_a_restart() {
    // Something to shoot that is saved with the world and takes a long time to
    // end: the mod's goblin, with more health.
    let mut r = rig(&[(
        "data/archetypes/target.ron".to_string(),
        format!(
            r#"Archetype(id: "{PACK}:target", persistence: Saved,
    spatial_layers: ["{MOD}:creature"],
    components: {{
        "manifold-sim:position": (), "manifold-sim:velocity": (), "manifold-sim:yaw": (),
        "manifold-sim:pitch": (), "manifold-sim:motion-mode": (),
        "manifold-nav:locomotion": (profile: "{MOD}:walker"),
        "manifold-nav:path-follower": (speed: 3.0),
        "{MOD}:enemy": (),
        "{MOD}:enemy--settings": (),
        "{MOD}:health": (),
        "{MOD}:health--public": (current: 1000),
        "{MOD}:health--settings": (max: 1000),
    }})
"#
        ),
    )]);
    let tower = r.put("tower", 0.0, 3.0);
    let at = r.at + glam::Vec3::new(2.0, 0.0, 3.0);
    let target = support::spawn(&mut r.server, &format!("{PACK}:target"), at);
    r.server.step(2).unwrap();
    let (tower_id, target_id) = (
        support::durable(&mut r.server, tower),
        support::durable(&mut r.server, target),
    );
    let rate = support::tick_rate(&mut r.server);
    r.server.step(rate * 3).unwrap();
    r.no_problems();
    let before = r.health(target).expect("the target");
    assert!(before < 1000, "the tower shot it: {before}");
    assert_eq!(paused_calls(&mut r.server, tower), 1, "the tower's timer");

    let mut r = r.restart();
    let tower = by_id(&mut r.server, tower_id).expect("the tower was saved");
    let target = by_id(&mut r.server, target_id).expect("the target was saved");
    let loaded = r.health(target).expect("the target");
    assert!(loaded <= before, "{loaded} after {before}");
    r.server.step(rate * 3).unwrap();
    r.no_problems();
    // TODAY: no paused call, and no shot in three seconds.
    assert_eq!(paused_calls(&mut r.server, tower), 0);
    assert_eq!(r.health(target), Some(loaded));
    r.server.shutdown().unwrap();
}
