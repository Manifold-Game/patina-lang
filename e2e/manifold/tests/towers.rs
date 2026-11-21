//! Rung 9 (the tower defense), end to end: `examples/scripts/04-tower-defense` as
//! `tests/mods/patina-towers` has it (the example's three scripts with the mod's own
//! keys, on the base library: base-vitals' Health over the engine's damage pipeline,
//! base-logic's Button and base-items' CoinPurse; its PathFollower the engine's own),
//! in a headless session.
//!
//! - `the_engines_follower_walks_a_placed_path`: what the rung stands on, with no
//!   Patina in it. An agent that is only data (a body that can walk, the engine's
//!   `manifold-nav:path-follower`) walks a placed path (`manifold-nav:path`) when it
//!   is told to; its progress goes from 0 to 1 and it stops at the end.
//! - `what_idle_paused_calls_cost_a_tick`: what a tick costs with 100 and with
//!   1,000 paused calls waiting and none due, against the same world with none.
//!   Printed for the report; the host's side only, since the mod is not called on
//!   such a tick. (Measured when a timer was a paused call for each component
//!   that has one. A timer is the engine's own now, and no paused call.)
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
//!   it.) The paused call of a thing spawned from an archetype is saved too, from
//!   engine `ea2d5b149`.
//! - `a_towers_timer_after_a_restart`: a tower's timer goes on after a save and a
//!   restart: the engine saves its time with the tower.
//! - `a_prefab_setting_is_held_to_what_it_carries`: `let goblin: Prefab with
//!   Enemy` set, as an editor sets it, to a prefab that carries `Enemy` and to one
//!   that does not.
//! - `timers_start_apart_and_keep_time`: twenty towers put on one tick fire on
//!   ticks of their own, each every 20; a `fire_rate` changed in data takes hold
//!   after the next shot.
//! - `an_enemy_dies_and_pays`: a tower a player built ends a goblin; the goblin is
//!   removed and its bounty is in that player's purse (`by.owner`, the engine's
//!   owner of the tower). A tower that is nobody's pays nobody.
//! - `a_save_in_the_middle_of_a_wave`: saved and started again between two
//!   spawns, the wave goes on at the same count.
//! - `a_failed_shot_does_not_stop_a_tower`: a run that fails is undone and said,
//!   and the tower fires at its next time (an interval later: the engine's rule).
//! - `a_timer_with_no_interval_says_so_and_tries_again`: a rate of zero. The
//!   timer's code does not run, a warning says there is no interval, and the timer
//!   looks again a second later.
//! - `a_tower_built_by_a_player_is_theirs`: `world.spawn(…, owner: player)` makes
//!   the engine's owner of the new entity that player; and a mod whose `mod.toml`
//!   does not ask for `entity.others` may not, and is told so.
//! - `a_live_edit_reaches_the_next_shot`: a tower's code edited while it runs. Its
//!   timer runs the new code at its next time and keeps its time. A timer added by
//!   an edit starts on things already in the world; one whose interval is
//!   rewritten is a new timer, and starts.
//! - `a_live_edit_reaches_the_next_wave`: the waves' code edited in the middle of
//!   a wave. The paused wave goes on where it was, in the new code.
//!
//! (An enemy that arrives costs lives and is removed: `a_wave_runs` counts them.)

mod support;

use manifold_ecs::Entity;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, reload, repo};

const MOD: &str = "patina-towers";
const PACK: &str = "patina-towers-pack";
/// base-vitals' Health: its part holds `current`, a float.
const HEALTH: &str = "base:health";

/// What the towers build on and the session loads (ladder-on-base): base-vitals'
/// Health, base-logic's Button, base-items' CoinPurse, and base-player's title style
/// and its layer (what the waves tell the world), with what they need.
fn base() -> Vec<std::path::PathBuf> {
    support::base_packs(&["base-player", "base-vitals", "base-logic", "base-items"])
}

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
    rig_with(&[], extra)
}

/// [`rig`], with `parts` on the player's body too.
fn rig_with(parts: &[&str], extra: &[(String, String)]) -> Rig {
    rig_as(parts, extra, &|manifest| manifest)
}

/// [`rig_with`], the mod's `mod.toml` as `manifest` makes it.
fn rig_as(parts: &[&str], extra: &[(String, String)], manifest: &dyn Fn(String) -> String) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let toml = dir.join("mod.toml");
    std::fs::write(&toml, manifest(std::fs::read_to_string(&toml).unwrap())).unwrap();
    let with: Vec<std::path::PathBuf> = std::iter::once(repo().join("tests/mods/test-patina"))
        .chain(base())
        .collect();
    let mut towers = Session::open(&dir, &with);
    let built = towers
        .build()
        .unwrap_or_else(|e| panic!("the towers compile: {e:#?}"));
    eprintln!(
        "a full build of {MOD} took {} ms; the component is {} bytes",
        built.took.as_millis(),
        built.size
    );
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, parts, true);
    // Its test enemies carry base-vitals' Health, and its players base-items' purse.
    support::players_on_base(&pack, &["base-vitals", "base-items"]);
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
    // The base packs the towers build on, and base-player's `base:title` style and
    // its HUD layer, for what the waves tell the world.
    let mut test = ModTest::at(tmp.join(MOD)).with_dev_mod(repo().join("tests/mods/test-patina"));
    for d in base() {
        test = test.with_dev_mod(d);
    }
    let booted = test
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
    // A player, so the ground around them is loaded.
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

    /// What is left of an enemy's health (base-vitals' `current`, whole in these
    /// tests), or none when the enemy is gone.
    fn health(&mut self, enemy: u64) -> Option<i64> {
        support::part_or_none(&mut self.server, enemy, HEALTH)
            .map(|b| support::f64_at(&b, &mut 0).round() as i64)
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
        .filter(|w| w.contains("nav") || w.contains("follow"))
        // Not the follower's: base-blocks (which base-items needs) declares contact
        // damage types whose hazard classes are base-survival's, which this session
        // doesn't load, and the engine says so once at load.
        .filter(|w| !w.contains("is in no hazard class"))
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
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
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
    assert_ne!(
        now, dummy,
        "the test wants the dummy's handle to have changed"
    );
    assert_eq!(r.health(now), Some(10));

    // A save keeps both paused calls: the world carrier's, and the keeper's, which
    // is a thing spawned from an archetype. (Engine `5936417bc` lost the second:
    // it saved such an entity as its archetype and what differed from it among
    // the components an archetype can hold. `ea2d5b149` saves the rest too.)
    assert_eq!(
        (
            paused_calls(&mut r.server, keeper),
            paused_calls(&mut r.server, carrier)
        ),
        (1, 1),
        "the paused calls the save kept"
    );

    // Each paused call goes on and hurts the dummy it kept: the frame holds the
    // dummy's lasting id, and the handle is this session's.
    let rate = support::tick_rate(&mut r.server);
    r.server.step(rate * 4).unwrap();
    r.no_problems();
    assert_eq!(
        (
            r.health(now),
            hits(&mut r.server, carrier, WATCH_HITS),
            hits(&mut r.server, keeper, KEEPER_HITS)
        ),
        (Some(8), 1, 1),
        "each paused call reached the entity it kept"
    );

    // And the keeper's var still holds the dummy.
    support::use_entity(&mut r.server, r.body, keeper);
    r.server.step(4).unwrap();
    r.no_problems();
    assert_eq!(
        (r.health(now), hits(&mut r.server, keeper, KEEPER_HITS)),
        (Some(6), 11),
        "the var reached the entity it kept"
    );
    r.server.shutdown().unwrap();
}

/// A tower's timer survives a save and a restart: the engine keeps its time with
/// the tower, saved with it, and it goes on at the tick it was due. No paused call
/// stands behind it. (When a timer was a paused call, this test asserted the one
/// call each tower owned, before and after; and on engine `5936417bc` that call was
/// lost at the save, which this test pinned until `ea2d5b149`.)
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
        {health}
    }})
"#,
            health = health_parts(1000),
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
    let interval = rate / 2;
    r.server.step(rate * 3).unwrap();
    r.no_problems();
    let before = r.health(target).expect("the target");
    assert!(before < 1000, "the tower shot it: {before}");
    assert_eq!(
        paused_calls(&mut r.server, tower),
        0,
        "a timer is the engine's, and no paused call"
    );

    let mut r = r.restart();
    by_id(&mut r.server, tower_id).expect("the tower was saved");
    let target = by_id(&mut r.server, target_id).expect("the target was saved");
    let loaded = r.health(target).expect("the target");
    assert!(loaded <= before, "{loaded} after {before}");
    // It goes on: five a shot, every 20 ticks, with no start of its own.
    let mut shots: Vec<u32> = Vec::new();
    let mut left = r.health(target).expect("the target");
    for tick in 1..=(rate * 3) {
        r.server.step(1).unwrap();
        let now = r.health(target).expect("the target");
        if now != left {
            assert_eq!(left - now, 5, "one shot");
            left = now;
            shots.push(tick);
        }
    }
    r.no_problems();
    eprintln!("after the restart the tower shot at ticks {shots:?}");
    assert!(shots.len() >= 5, "{shots:?}");
    assert!(
        shots[0] <= interval,
        "its next shot was already due: {shots:?}"
    );
    for pair in shots.windows(2) {
        assert_eq!(pair[1] - pair[0], interval, "{shots:?}");
    }
    r.server.shutdown().unwrap();
}

/// A tower of the test's own, in the pack: the mod's Tower with `settings`.
fn tower_data(name: &str, settings: &str) -> (String, String) {
    (
        format!("data/archetypes/{name}.ron"),
        format!(
            r#"Archetype(id: "{PACK}:{name}", persistence: Saved,
    components: {{
        "manifold-sim:position": (),
        "{MOD}:tower": (),
        "{MOD}:tower--settings": ({settings}),
    }})
"#
        ),
    )
}

/// base-vitals' Health at `h` and at most `h`, with what it needs on the thing: the
/// stats it is bounded by (`base:max_health`) and the engine's damage receiver over
/// `base:health`.
fn health_parts(h: i64) -> String {
    format!(
        r#""manifold-gameplay:stats": (base: {{ "base:max_health": {h}.0 }}),
        "manifold-gameplay:damage-receiver": (resource: "base:health",
            death: (corpse: Linger(ticks: 400), despawn: AfterCorpse)),
        "base:health": (current: {h}.0),
        "base:health--settings": (max: {h}.0),"#
    )
}

/// An enemy of the test's own, in the pack: the mod's goblin with `health` as its
/// Health (nothing, for an enemy with no Health at all).
fn enemy_data(name: &str, health: Option<i64>) -> (String, String) {
    let health = health.map_or(String::new(), |h| format!("\n        {}", health_parts(h)));
    (
        format!("data/archetypes/{name}.ron"),
        format!(
            r#"Archetype(id: "{PACK}:{name}", persistence: Session,
    spatial_layers: ["{MOD}:creature"],
    components: {{
        "manifold-sim:position": (), "manifold-sim:velocity": (), "manifold-sim:yaw": (),
        "manifold-sim:pitch": (), "manifold-sim:motion-mode": (),
        "manifold-nav:locomotion": (profile: "{MOD}:walker"),
        "manifold-nav:path-follower": (speed: 3.0),
        "{MOD}:enemy": (),
        "{MOD}:enemy--settings": (),{health}
    }})
"#
        ),
    )
}

impl Rig {
    /// Spawn the pack's `name`, `x` metres to the player's side and `z` ahead.
    fn put_own(&mut self, name: &str, x: f32, z: f32) -> u64 {
        support::spawn(
            &mut self.server,
            &format!("{PACK}:{name}"),
            self.at + glam::Vec3::new(x, 0.0, z),
        )
    }
}

const TOWER_SETTINGS: &str = "patina-towers:tower--settings";
/// `fire_rate` among the tower's settings, in the order the script declares them.
const FIRE_RATE: u16 = 2;

#[test]
fn timers_start_apart_and_keep_time() {
    use manifold_engine::dyn_value::DynScalar;
    // Twenty towers that reach 1.5 m and take one away a shot, each with a sturdy
    // enemy of its own beside it and nothing else in reach.
    let mut r = rig(&[
        tower_data("sniper", "range: 1.5, damage: 1"),
        enemy_data("sturdy", Some(1000)),
    ]);
    const N: usize = 20;
    let across = |i: usize| 3.0 * i as f32 - 30.0;
    let targets: Vec<u64> = (0..N)
        .map(|i| r.put_own("sturdy", across(i) + 1.0, 6.0))
        .collect();
    r.server.step(2).unwrap();
    // All twenty on one tick.
    let towers: Vec<u64> = (0..N)
        .map(|i| r.put_own("sniper", across(i), 6.0))
        .collect();
    let rate = support::tick_rate(&mut r.server);
    let interval = rate / 2;
    let mut shots: Vec<Vec<u32>> = vec![Vec::new(); N];
    let mut left = [1000i64; N];
    let mut tick = 0;
    let mut watch = |r: &mut Rig, ticks: u32, shots: &mut Vec<Vec<u32>>| {
        for _ in 0..ticks {
            r.server.step(1).unwrap();
            tick += 1;
            for i in 0..N {
                let now = r.health(targets[i]).expect("the target");
                if now != left[i] {
                    assert_eq!(left[i] - now, 1, "one shot, one away (tower {i})");
                    left[i] = now;
                    shots[i].push(tick);
                }
            }
        }
    };
    watch(&mut r, interval * 4 + 6, &mut shots);
    r.no_problems();
    let firsts: Vec<u32> = shots.iter().map(|s| *s.first().expect("it shot")).collect();
    let mut places: Vec<u32> = firsts.iter().map(|t| t % interval).collect();
    places.sort_unstable();
    places.dedup();
    eprintln!(
        "twenty towers put on one tick: their first shots at ticks {firsts:?}, on {} different ticks of the {interval}",
        places.len()
    );
    for (i, s) in shots.iter().enumerate() {
        assert!(s.len() >= 4, "tower {i} shot {} times", s.len());
        assert!(
            s[0] <= interval + 4,
            "tower {i}'s first shot at tick {}",
            s[0]
        );
        for pair in s.windows(2) {
            assert_eq!(pair[1] - pair[0], interval, "tower {i}: {s:?}");
        }
    }
    assert!(
        places.len() >= 6,
        "towers made together do not fire together: {firsts:?}"
    );

    // `fire_rate` changed in data: the wait in flight is the one it was, and the
    // interval is read again after the next shot.
    let before = shots[0].len();
    support::set_setting(
        &mut r.server,
        towers[0],
        TOWER_SETTINGS,
        FIRE_RATE,
        DynScalar::F64(4.0),
    );
    watch(&mut r, interval * 3, &mut shots);
    r.no_problems();
    let after: Vec<u32> = shots[0][before - 1..].to_vec();
    let gaps: Vec<u32> = after.windows(2).map(|p| p[1] - p[0]).collect();
    eprintln!(
        "tower 0 after `fire_rate` went from 2/s to 4/s: the gaps between its shots {gaps:?}"
    );
    assert_eq!(gaps[0], interval, "the shot already waited for: {gaps:?}");
    assert!(gaps.len() >= 4, "{gaps:?}");
    assert!(
        gaps[1..].iter().all(|g| *g == interval / 2),
        "then four a second: {gaps:?}"
    );
    // The others keep their time.
    for (i, s) in shots.iter().enumerate().skip(1) {
        for pair in s.windows(2) {
            assert_eq!(pair[1] - pair[0], interval, "tower {i}: {s:?}");
        }
    }
    r.server.shutdown().unwrap();
}

#[test]
fn an_enemy_dies_and_pays() {
    use manifold_engine::entity_identity::Owner;
    // The player carries base-items' purse; its balance is the coins' mirror in the
    // owner part.
    const PURSE: &str = "base:coin_purse--owner";
    let mut r = rig_with(&["base:coin_purse", PURSE], &[]);
    let balance = |server: &mut Server, body: u64| {
        support::varint(&support::part(server, body, PURSE), &mut 0)
    };
    let body = r.body;
    let player = player_of(&mut r.server, body);
    let goblin = r.put("goblin", 2.0, 4.0);
    // The player builds a tower: the script spawns it as theirs (`owner: by`).
    let builder = r.put("builder", 0.0, 4.0);
    r.server.step(2).unwrap();
    support::use_entity(&mut r.server, body, builder);
    r.server.step(2).unwrap();
    let towers = all_carrying(&mut r.server, "patina-towers:tower");
    assert_eq!(towers.len(), 1, "the tower the player built");
    assert_eq!(
        owner_of(&mut r.server, towers[0]),
        Some(Owner::Player(player)),
        "the tower is ada's"
    );
    assert_eq!(balance(&mut r.server, body), 0);

    // Two shots end the goblin: its Health says who did it, once, and the Enemy
    // beside it pays the bounty to that tower's owner and removes itself.
    let rate = support::tick_rate(&mut r.server);
    let mut healths = vec![r.health(goblin)];
    for _ in 0..rate * 2 {
        r.server.step(1).unwrap();
        let now = r.health(goblin);
        if Some(&now) != healths.last() {
            healths.push(now);
        }
    }
    r.no_problems();
    assert_eq!(
        healths,
        [Some(10), Some(5), Some(0), None],
        "hurt to nothing, then gone"
    );
    assert!(!support::alive(&mut r.server, goblin));
    // The bounty is in the purse of the player who owns the tower: `by.owner` is
    // the engine's owner of the tower (rows carry it from engine `ee4543477`;
    // before it `by.owner` was none for everything, and this was 0).
    assert_eq!(
        balance(&mut r.server, body),
        5,
        "the goblin's bounty, in ada's purse"
    );

    // A tower that is nobody's (the test puts it there, so it is the world's)
    // ends another goblin: no player owns it, `by.owner` is none, nobody is paid.
    let far = r.at + glam::Vec3::new(0.0, 0.0, 60.0);
    support::place(&mut r.server, towers[0], far);
    let second = r.put("goblin", 2.0, -4.0);
    let unowned = r.put("tower", 0.0, -4.0);
    r.server.step(rate * 2).unwrap();
    r.no_problems();
    assert_eq!(owner_of(&mut r.server, unowned), Some(Owner::World));
    assert!(
        !support::alive(&mut r.server, second),
        "the second goblin is gone"
    );
    assert_eq!(balance(&mut r.server, body), 5, "nobody was paid for it");
    r.server.shutdown().unwrap();
}

/// The cave mouth, the road from it and the lever, set on the world's Waves, with
/// `wave_count` waves: the carrier and the lever.
fn the_field(r: &mut Rig, wave_count: i64) -> (u64, u64) {
    use manifold_engine::dyn_value::DynScalar;
    let carrier = carrying(&mut r.server, "patina-towers:waves").expect("the world's carrier");
    let marker = r.put("marker", 2.0, 2.0);
    let road = r.put("road", 2.0, 2.0);
    let lever = r.put("lever", -2.0, 0.0);
    r.server.step(2).unwrap();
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
    support::set_setting(
        &mut r.server,
        carrier,
        WAVES_SETTINGS,
        5,
        DynScalar::I64(wave_count),
    );
    r.server.step(2).unwrap();
    (carrier, lever)
}

/// Every live entity carrying part `key`.
fn all_carrying(server: &mut Server, key: &'static str) -> Vec<u64> {
    server
        .with_world(move |world| {
            let id = patina_manifold::decls::type_id(key);
            world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
                .filter(|(_, c)| c.get_bytes(id).is_some())
                .map(|(e, _)| Entity(e).to_bits())
                .collect()
        })
        .unwrap()
}

#[test]
fn a_save_in_the_middle_of_a_wave() {
    let mut r = rig(&[]);
    let (carrier, lever) = the_field(&mut r, 2);
    support::use_entity(&mut r.server, r.body, lever);
    // Wave 1 is seven goblins. Until the third is out, and a little after: the
    // wave is between two spawns.
    let mut ticks = 0;
    while count(&mut r.server, "patina-towers:enemy") < 3 {
        r.server.step(1).unwrap();
        ticks += 1;
        assert!(ticks < 200, "three goblins in 200 ticks");
    }
    r.server.step(5).unwrap();
    r.no_problems();
    assert_eq!(waves(&mut r.server, carrier), (true, 1, 20));
    assert_eq!(
        paused_calls(&mut r.server, carrier),
        1,
        "the wave, between two spawns"
    );

    // Saved, stopped, started again. The wave is as it was. Its goblins are not:
    // their prefab says they last a session.
    let mut r = r.restart();
    let carrier = carrying(&mut r.server, "patina-towers:waves").expect("the world's carrier");
    assert_eq!(waves(&mut r.server, carrier), (true, 1, 20));
    // The wave; and, on a tick when a goblin has just come, the call held for it.
    assert!(paused_calls(&mut r.server, carrier) >= 1);

    // It goes on at the same count: the four goblins still to come, 0.6 s apart,
    // then wave 2's nine. (It went on while the player joined, so the first of
    // them may be out already; the three from before the restart are not among
    // them.)
    assert!(count(&mut r.server, "patina-towers:enemy") <= 3);
    let rate = support::tick_rate(&mut r.server);
    let mut came: Vec<u32> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut over_at = None;
    for tick in 0..=(rate * 60) {
        if tick > 0 {
            r.server.step(1).unwrap();
        }
        for enemy in all_carrying(&mut r.server, "patina-towers:enemy") {
            if seen.insert(enemy) {
                came.push(tick);
            }
        }
        if !waves(&mut r.server, carrier).0 {
            over_at = Some(tick);
            break;
        }
    }
    r.no_problems();
    eprintln!(
        "after the restart goblins came at ticks {came:?}; the waves were over at {over_at:?}"
    );
    assert!(over_at.is_some(), "the waves end");
    assert_eq!(came.len(), 4 + 9, "four more of wave 1, then wave 2");
    for pair in came[..4].windows(2) {
        assert!(
            pair[0] == 0 || pair[1] - pair[0] == 24,
            "0.6 s apart: {came:?}"
        );
    }
    assert!(came[3] <= 24 * 4, "{came:?}");
    assert_eq!(
        waves(&mut r.server, carrier),
        (false, 2, 20 - 4 - 9),
        "each that arrived cost a life"
    );
    r.server.shutdown().unwrap();
}

/// How many runs have failed: each problem once, and each time the feed says it
/// happened again (a problem that repeats within fifteen seconds is one problem
/// with a count, which is what a creator sees of it).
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
fn a_failed_shot_does_not_stop_a_tower() {
    // An enemy with no Health, nearer the tower than a sturdy one: the tower picks
    // it, and its `hurt` has nothing to land on.
    let mut r = rig(&[enemy_data("hollow", None), enemy_data("sturdy", Some(1000))]);
    let hollow = r.put_own("hollow", 1.0, 4.0);
    let sturdy = r.put_own("sturdy", 3.0, 4.0);
    r.server.step(2).unwrap();
    let tower = r.put("tower", 0.0, 4.0);
    let rate = support::tick_rate(&mut r.server);
    let interval = rate / 2;
    // Three of its times: each run fails, is undone, and is said.
    let mut failed_at: Vec<u32> = Vec::new();
    let mut said = 0;
    for tick in 1..=(interval * 3 + 6) {
        r.server.step(1).unwrap();
        let now = failures(&mut r.server);
        if now > said {
            failed_at.push(tick);
            said = now;
        }
    }
    let notices = support::notices(&mut r.server);
    eprintln!(
        "a tower whose shot fails, at ticks {failed_at:?}, says once (and counts the times): {notices:#?}"
    );
    assert_eq!(notices.len(), 1, "one problem, however often: {notices:#?}");
    assert!(failed_at.len() >= 3, "{failed_at:?}");
    // The engine sets a timer whose run failed one interval on. (When a timer
    // was a paused call, the next call started at the failed one's clean-up, a
    // tick or two later, and this allowed for those.)
    for pair in failed_at.windows(2) {
        assert_eq!(pair[1] - pair[0], interval, "{failed_at:?}");
    }
    assert!(
        notices
            .iter()
            .all(|n| n.contains("doesn't carry that mod's component")),
        "{notices:#?}"
    );
    assert_eq!(r.health(sturdy), Some(1000), "a failed run did nothing");
    assert_eq!(paused_calls(&mut r.server, tower), 0, "no paused call");

    // The hollow one out of reach: the tower fires at its next time, and keeps it.
    let far = r.at + glam::Vec3::new(0.0, 0.0, 60.0);
    support::place(&mut r.server, hollow, far);
    let mut shots: Vec<u32> = Vec::new();
    let mut left = 1000;
    let moved = interval * 3 + 6;
    for tick in (moved + 1)..=(moved + interval * 3) {
        r.server.step(1).unwrap();
        let now = r.health(sturdy).expect("the sturdy one");
        if now != left {
            left = now;
            shots.push(tick);
        }
    }
    eprintln!("then it shot at ticks {shots:?}");
    assert!(shots.len() >= 2, "{shots:?}");
    // Its next time: within an interval of its last failed run, with at most one
    // more failed run on the way.
    assert!(shots[0] - moved <= interval, "{shots:?}");
    assert!(failures(&mut r.server) <= said + 1);
    for pair in shots.windows(2) {
        assert_eq!(pair[1] - pair[0], interval, "{shots:?}");
    }
    r.server.shutdown().unwrap();
}

/// A warning a mod's code logged, as the feed has it: its tick, its words, and
/// the line and column it is said at.
type Warning = (u64, String, Option<(u32, u32)>);

/// The warnings a mod's code logged, as the feed has them.
fn warnings(server: &mut Server) -> Vec<Warning> {
    use manifold_wasm_host_core::diagnostics::{FeedRecord, ScriptFeedLog};
    server
        .with_world(|world| {
            world
                .resource::<ScriptFeedLog>()
                .since(0)
                .into_iter()
                .filter_map(|(_, record)| match record {
                    FeedRecord::Log(log) => {
                        Some((log.tick, log.message, log.at.map(|at| (at.line, at.column))))
                    }
                    _ => None,
                })
                .collect()
        })
        .unwrap()
}

/// A rate of zero: `1 / fire_rate` is no time between runs, and a rate of zero
/// means never.
///
/// The interval is read before the timer's code. When it is no time above zero the
/// code does not run: a warning says so, where the interval is written, and the
/// engine is answered one second, so the timer looks again then. For as long as
/// the rate is zero the tower does not fire and says so once a second; nothing
/// fails.
///
/// (When a timer was a paused call, the run that read such an interval failed: it
/// was undone, so no shot landed, and it was a problem in the feed, counted. Now no
/// run fails, so the words are a warning in the feed's log, one each second.)
#[test]
fn a_timer_with_no_interval_says_so_and_tries_again() {
    use manifold_engine::dyn_value::DynScalar;
    let mut r = rig(&[enemy_data("sturdy", Some(1000))]);
    let sturdy = r.put_own("sturdy", 2.0, 4.0);
    r.server.step(2).unwrap();
    let tower = r.put("tower", 0.0, 4.0);
    let rate = support::tick_rate(&mut r.server);
    r.server.step(rate * 2).unwrap();
    r.no_problems();
    assert!(warnings(&mut r.server).is_empty());
    let before = r.health(sturdy).expect("the sturdy one");
    assert!(before < 1000, "the tower shoots: {before}");

    support::set_setting(
        &mut r.server,
        tower,
        TOWER_SETTINGS,
        FIRE_RATE,
        DynScalar::F64(0.0),
    );
    r.server.step(rate * 5).unwrap();
    r.no_problems();
    assert_eq!(
        r.health(sturdy),
        Some(before),
        "no shot lands while there is no interval"
    );
    let said = warnings(&mut r.server);
    eprintln!(
        "a tower with a rate of zero was warned of {} times, first: {:?}",
        said.len(),
        said.first()
    );
    // At the time it was due, then once a second.
    assert!((5..=6).contains(&said.len()), "{said:#?}");
    for pair in said.windows(2) {
        assert_eq!(pair[1].0 - pair[0].0, u64::from(rate), "{said:#?}");
    }
    // Where the interval is written.
    let tower_text = r.towers.file("tower.pta");
    let (line, text) = tower_text
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains("on every"))
        .expect("the timer");
    let column = text.find("1 / fire_rate").expect("the interval") as u32 + 1;
    for (_, words, at) in &said {
        assert!(
            words.starts_with("`every` needs a time above zero between runs"),
            "{words}"
        );
        assert_eq!(*at, Some((line as u32 + 1, column)), "said at the interval");
    }
    assert_eq!(paused_calls(&mut r.server, tower), 0, "no paused call");

    // The rate put right: the timer finds it within a second and shoots on, twice
    // a second.
    support::set_setting(
        &mut r.server,
        tower,
        TOWER_SETTINGS,
        FIRE_RATE,
        DynScalar::F64(2.0),
    );
    r.server.step(rate * 3).unwrap();
    let again = r.health(sturdy).expect("the sturdy one");
    assert!(
        before - again >= 20,
        "it shoots twice a second again: {before} then {again}"
    );
    assert_eq!(
        warnings(&mut r.server).len(),
        said.len(),
        "nothing more is said once there is an interval"
    );
    r.server.shutdown().unwrap();
}

/// How many paused calls the engine holds for the mod, and how many it has lost
/// (ones whose code is gone) and not yet handed back.
fn task_stats(server: &mut Server) -> String {
    server
        .with_world(|world| format!("{:?}", manifold_server_state::guest_tasks::stats(world)))
        .unwrap()
}

/// A watch on one enemy's health: each change, with the tick it was seen at and
/// what it took.
struct Watch {
    target: u64,
    tick: u32,
    left: i64,
    shots: Vec<(u32, i64)>,
}

impl Watch {
    fn look(&mut self, r: &mut Rig) {
        let now = r.health(self.target).expect("the target");
        if now != self.left {
            self.shots.push((self.tick, self.left - now));
            self.left = now;
        }
    }

    fn step(&mut self, r: &mut Rig, ticks: u32) {
        for _ in 0..ticks {
            r.server.step(1).unwrap();
            self.tick += 1;
            self.look(r);
        }
    }

    /// The save just made reloads, in the one tick that takes.
    fn reload(&mut self, r: &mut Rig) {
        reload::reloaded(&mut r.server, MOD);
        self.tick += 1;
        self.look(r);
    }
}

#[test]
fn a_live_edit_reaches_the_next_shot() {
    const KEEPER_HITS: &str = "patina-towers:keeper--public";
    let mut r = rig(&[enemy_data("sturdy", Some(100_000))]);
    let sturdy = r.put_own("sturdy", 2.0, 4.0);
    let keeper = r.put("keeper", -4.0, 0.0);
    r.server.step(2).unwrap();
    let tower = r.put("tower", 0.0, 4.0);
    let rate = support::tick_rate(&mut r.server);
    let interval = rate / 2;
    let mut w = Watch {
        target: sturdy,
        tick: 0,
        left: 100_000,
        shots: Vec::new(),
    };
    w.step(&mut r, interval * 3);
    r.no_problems();
    assert!(
        w.shots.len() >= 2 && w.shots.iter().all(|s| s.1 == 5),
        "{:?}",
        w.shots
    );

    // The tower's code edited: twice the damage. Its timer is the same timer (the
    // engine knows it by the number its interval as written gives it), and runs
    // the new code at its next time.
    let before = w.shots.len();
    let tower_text = r.towers.file("tower.pta");
    let harder = tower_text.replace(
        "foe.Health.hurt(damage, by: entity)",
        "foe.Health.hurt(damage * 2.0, by: entity)",
    );
    assert_ne!(harder, tower_text);
    r.towers.save("tower.pta", &harder).expect("it compiles");
    w.reload(&mut r);
    w.step(&mut r, interval * 3);
    r.no_problems();
    let after = &w.shots[before..];
    assert!(
        after.len() >= 2 && after.iter().all(|s| s.1 == 10),
        "{:?}",
        w.shots
    );
    assert_eq!(
        after[0].0 - w.shots[before - 1].0,
        interval,
        "it kept its time across the edit: {:?}",
        w.shots
    );

    // A timer added by an edit, to a component that is already on something in
    // the world: it starts.
    let keeper_text = r.towers.file("keeper.pta");
    let ticking = keeper_text.replace(
        "    on use(by: Entity) {
        if let foe: Entity with Health = kept {",
        "    on every 0.5s {
        hits += 100
    }

    on use(by: Entity) {
        if let foe: Entity with Health = kept {",
    );
    assert_ne!(ticking, keeper_text);
    r.towers.save("keeper.pta", &ticking).expect("it compiles");
    w.reload(&mut r);
    w.step(&mut r, rate * 2);
    r.no_problems();
    let hits = support::first_int(&mut r.server, keeper, KEEPER_HITS);
    assert!(
        (300..=400).contains(&hits),
        "the keeper's new timer ran three or four times in two seconds: {hits}"
    );
    assert_eq!(paused_calls(&mut r.server, keeper), 0, "no paused call");

    // The tower's interval rewritten: a new timer, which the engine starts; the
    // old one is declared no more.
    let slower = harder.replace("on every 1 / fire_rate", "on every 2 / fire_rate");
    assert_ne!(slower, harder);
    r.towers.save("tower.pta", &slower).expect("it compiles");
    w.reload(&mut r);
    let before = w.shots.len();
    w.step(&mut r, interval * 6);
    r.no_problems();
    let after: Vec<u32> = w.shots[before..].iter().map(|s| s.0).collect();
    eprintln!(
        "after the interval was rewritten the tower shot at ticks {after:?}; the engine holds {}",
        task_stats(&mut r.server)
    );
    assert!(after.len() >= 2, "{:?}", w.shots);
    for pair in after.windows(2) {
        assert_eq!(pair[1] - pair[0], interval * 2, "{:?}", w.shots);
    }
    assert_eq!(paused_calls(&mut r.server, tower), 0, "no paused call");
    r.server.shutdown().unwrap();
}

/// What the player was told in the title style, in order.
fn titles(c: &Client) -> Vec<String> {
    c.messages()
        .iter()
        .filter(|m| m.style.as_deref() == Some("base:title"))
        .map(|m| m.text.clone())
        .collect()
}

#[test]
fn a_live_edit_reaches_the_next_wave() {
    let mut r = rig(&[]);
    let (carrier, lever) = the_field(&mut r, 2);
    support::use_entity(&mut r.server, r.body, lever);
    let mut ticks = 0;
    while count(&mut r.server, "patina-towers:enemy") < 2 {
        r.server.step_with(&mut [&mut r.ada], 1).unwrap();
        ticks += 1;
        assert!(ticks < 200, "two goblins in 200 ticks");
    }
    assert_eq!(waves(&mut r.server, carrier), (true, 1, 20));

    // The waves' words edited in the middle of wave 1. The wave is a paused call
    // whose waits and what they keep are as they were, so it goes on where it
    // was, in the new code.
    let text = r.towers.file("waves.pta");
    let edited = text.replace("\"Wave {number}\"", "\"Round {number}\"");
    assert_ne!(edited, text);
    r.towers.save("waves.pta", &edited).expect("it compiles");
    reload::reloaded_with(&mut r.server, &mut [&mut r.ada], MOD);
    assert_eq!(paused_calls(&mut r.server, carrier), 1, "the same wave");

    let rate = support::tick_rate(&mut r.server);
    let mut over = false;
    for _ in 0..rate * 60 {
        r.server.step_with(&mut [&mut r.ada], 1).unwrap();
        if !waves(&mut r.server, carrier).0 {
            over = true;
            break;
        }
    }
    r.server.step_with(&mut [&mut r.ada], 4).unwrap();
    r.no_problems();
    assert!(over, "the waves end");
    // Seven goblins in wave 1 and nine in wave 2, each a life: none came twice,
    // none was lost to the edit.
    assert_eq!(waves(&mut r.server, carrier), (false, 2, 20 - 7 - 9));
    // Each title is the message of the code that told it: the wave's number is its
    // argument, which the harness doesn't record (screens-text-1 ask E7).
    let told = titles(&r.ada);
    assert!(
        told.len() == 3
            && support::is_template(&told[0], &["Wave ", "$number"])
            && support::is_template(&told[1], &["Round ", "$number"])
            && support::is_text(&told[2], "You held the castle!"),
        "wave 1 was named by the code it began in; wave 2 by the new: {told:?}"
    );
    r.server.shutdown().unwrap();
}

#[test]
fn a_prefab_setting_is_held_to_what_it_carries() {
    use manifold_engine::dyn_value::DynScalar;
    /// `goblin` among the waves' settings, in the order the script declares them.
    const GOBLIN: u16 = 3;
    // The mod booted: its own defaults (`@patina-towers:goblin`, `…:brute`) carry
    // `Enemy`, which is what `Prefab with Enemy` asks.
    let mut r = rig(&[]);
    let carrier = carrying(&mut r.server, "patina-towers:waves").expect("the world's carrier");
    // The setting changed, as an editor changes it: what the engine says.
    let set = |r: &mut Rig, prefab: &'static str| -> String {
        r.server
            .with_world(move |world| {
                let templates = std::sync::Arc::clone(
                    &world
                        .resource::<std::sync::Arc<manifold_engine::archetype::ArchetypeTemplates>>(
                        ),
                );
                let id = templates.id(prefab).expect("the prefab");
                let batch = manifold_server_state::settings::SettingsBatch {
                    editor: manifold_server_state::settings::Editor::Host,
                    edits: vec![manifold_server_state::settings::SettingEdit {
                        entity: manifold_engine::entity_identity::durable_id(
                            world,
                            Entity::from_bits(carrier).unwrap(),
                        ),
                        component: WAVES_SETTINGS.to_string(),
                        field: GOBLIN,
                        change: manifold_server_state::settings::SettingChange::Set(
                            DynScalar::RegistryRef(id.raw()),
                        ),
                        expect: None,
                    }],
                };
                format!(
                    "{:?}",
                    manifold_server_state::settings::apply(world, &batch)
                )
            })
            .unwrap()
    };
    // A brute is an enemy.
    let brute = set(&mut r, "patina-towers:brute");
    assert!(brute.starts_with("Applied"), "{brute}");
    // A marker is not: the engine refuses it, and the setting stays.
    let marker = set(&mut r, "patina-towers:marker");
    eprintln!("a prefab that does not carry what the setting asks: {marker}");
    assert!(marker.starts_with("Refused"), "{marker}");
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// The player whose body `body` is, as the engine names an owner.
fn player_of(server: &mut Server, body: u64) -> [u8; 16] {
    server
        .with_world(move |world| {
            let body = Entity::from_bits(body).unwrap().0;
            world
                .resource::<manifold_server_state::connection_set::ConnectionSet>()
                .iter()
                .find(|e| e.player_entity == Some(body))
                .map(|e| e.persistent_uuid.0)
        })
        .unwrap()
        .expect("a connected player")
}

/// Who the engine says owns `entity`.
fn owner_of(server: &mut Server, entity: u64) -> Option<manifold_engine::entity_identity::Owner> {
    server
        .with_world(move |world| {
            world
                .hecs_ref()
                .get::<&manifold_engine::entity_identity::EntityOwner>(
                    Entity::from_bits(entity).unwrap().0,
                )
                .map(|o| o.owner.clone())
                .ok()
        })
        .unwrap()
}

#[test]
fn a_tower_built_by_a_player_is_theirs() {
    use manifold_engine::entity_identity::Owner;
    const BUILT: &str = "patina-towers:builder--public";
    let mut r = rig(&[]);
    let player = player_of(&mut r.server, r.body);
    let builder = r.put("builder", 0.0, 3.0);
    r.server.step(2).unwrap();
    assert_eq!(count(&mut r.server, "patina-towers:tower"), 0);

    // The player uses the builder: `world.spawn(tower, at: …, owner: by)`.
    support::use_entity(&mut r.server, r.body, builder);
    r.server.step(4).unwrap();
    r.no_problems();
    assert_eq!(support::first_int(&mut r.server, builder, BUILT), 1);
    let towers = all_carrying(&mut r.server, "patina-towers:tower");
    assert_eq!(towers.len(), 1, "one tower was built");
    assert_eq!(
        owner_of(&mut r.server, towers[0]),
        Some(Owner::Player(player)),
        "and it is the player's own"
    );
    // The builder itself, put there by the test, is the world's.
    assert_eq!(owner_of(&mut r.server, builder), Some(Owner::World));
    r.server.shutdown().unwrap();

    // The same mod without `entity.others` in its `mod.toml`: it may not spawn for
    // someone else. Since the build checks a mod's `[permissions] uses` against its calls
    // (criterion-5, P0445; `world.spawn` needs `entity.others` when given an `owner:`), it
    // isn't built: the error is at the spawn, and names the node. (Before, it was built, and
    // the engine refused the spawn at the call; the engine's refusal is its own tests'.)
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let toml = dir.join("mod.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let without = text.replace("\"entity.others\", ", "");
    assert_ne!(without, text, "the towers mod lists `entity.others`");
    std::fs::write(&toml, without).unwrap();
    let with: Vec<std::path::PathBuf> = std::iter::once(repo().join("tests/mods/test-patina"))
        .chain(base())
        .collect();
    let errors = Session::open(&dir, &with)
        .build()
        .err()
        .expect("towers without `entity.others` aren't built");
    let script = std::fs::read_to_string(dir.join("scripts/builder.pta")).unwrap();
    let line = support::line_of(&script, "world.spawn(tower");
    assert!(
        errors
            .iter()
            .any(|e| e.starts_with(&format!("scripts/builder.pta:{line}:"))
                && e.contains("P0445")
                && e.contains("entity.others")),
        "{errors:#?}"
    );
}
