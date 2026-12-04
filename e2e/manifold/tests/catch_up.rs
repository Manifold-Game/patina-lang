//! A component's catch-up when its entity comes back (B5, H7; catchup-countdown,
//! catch-ups): the test mod `tests/mods/patina-catchup`, a hive saved with the world
//! whose `on every 1s` makes honey and whose `on catch_up(missed, away)` records what
//! it hears.
//!
//! - `a_hive_catches_up_after_the_server_was_off`: the hive's timer runs, the world
//!   credits server-off time (`manifold:offline-credit`), and the server is off for
//!   ten seconds. When the hive comes back its catch-up runs once, before its timer:
//!   `away` is at least the ten seconds, and `missed` at least the runs of its timer
//!   in them, which it adds to its honey.
//! - `a_hive_spawned_now_hears_no_catch_up`: a hive that never left hears nothing.
//! - `a_sleeping_hive_catches_up_when_it_wakes` (H7): the hive is put to sleep as the
//!   AI's LOD pass puts a far creature down (`Dormant`), for five seconds: its timer
//!   stands still, and when it wakes its catch-up runs once with the time asleep and
//!   the runs it missed.
//! - `a_hive_on_a_players_body_catches_up_when_they_rejoin` (B5): every body carries
//!   the hive; Ada leaves for five seconds and joins again as herself, and the hive on
//!   the body that comes back hears the time she was away once.
//! - `a_world_starts_once_its_ground_is_loaded` (world start): the mod's `Field`, on
//!   every world, lays a stone near where players arrive in its `on start`. The
//!   engine holds the start until that ground is loaded, so the spawn is never
//!   refused: one start, one stone, no script problem.
//! - `a_world_nobody_entered_still_starts`: the same with no player at all: the
//!   engine loads the ground for the start itself.

mod support;

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack};

const MOD: &str = "patina-catchup";
const PACK: &str = "patina-e2e-catchup";
const HIVE: &str = "patina-catchup:hive";
const HIVE_PUBLIC: &str = "patina-catchup:hive--public";

struct Rig {
    server: Server,
    _player: Client,
    at: glam::Vec3,
    _session: Session,
    tmp: tempfile::TempDir,
}

/// Serve the mod built under `tmp`, its world saved there, with a player so the
/// ground around them is loaded.
fn serve(tmp: &std::path::Path) -> (Server, Client, glam::Vec3) {
    let booted = ModTest::at(tmp.join(MOD))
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
    let mut player = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = player
            .player_id()
            .and_then(|id| support::body_of(&mut server, id));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut player], 1).unwrap();
    }
    let body = body.expect("ada's body");
    server.step(20).unwrap();
    let at = support::position(&mut server, body);
    (server, player, at)
}

fn rig() -> Rig {
    rig_with(&[])
}

/// [`rig`], every player's body carrying `parts`.
fn rig_with(parts: &[&str]) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(&tmp.path().join(PACK), PACK, parts, true);
    let (server, player, at) = serve(tmp.path());
    Rig {
        server,
        _player: player,
        at,
        _session: session,
        tmp,
    }
}

/// What the hive's synced part holds: its honey, how many catch-ups it heard, the
/// runs the last one missed and how long it was away (seconds).
#[derive(Debug, PartialEq)]
struct Hive {
    honey: i64,
    caught_up: i64,
    missed: i64,
    away: f64,
}

impl Rig {
    fn restart_after(self, off: std::time::Duration) -> Rig {
        let Rig {
            server,
            _player,
            _session,
            tmp,
            ..
        } = self;
        drop(_player);
        server.shutdown().unwrap();
        std::thread::sleep(off);
        let (server, player, at) = serve(tmp.path());
        Rig {
            server,
            _player: player,
            at,
            _session,
            tmp,
        }
    }

    fn hive(&mut self, entity: u64) -> Hive {
        let b = support::part_or_none(&mut self.server, entity, HIVE_PUBLIC).expect("a hive");
        let mut at = 0;
        Hive {
            honey: support::int_at(&b, &mut at),
            caught_up: support::int_at(&b, &mut at),
            missed: support::int_at(&b, &mut at),
            away: support::f64_at(&b, &mut at),
        }
    }

    fn by_id(&mut self, id: u64) -> Option<u64> {
        self.server
            .with_world(move |world| {
                manifold_engine::entity_identity::resolve(world, id).map(|e| e.to_bits())
            })
            .unwrap()
    }

    fn no_problems(&mut self) {
        assert!(
            support::problems(&mut self.server).is_empty(),
            "{:#?}",
            support::notices(&mut self.server)
        );
    }
}

#[test]
fn a_hive_catches_up_after_the_server_was_off() {
    let mut r = rig();
    let hive = support::spawn(&mut r.server, HIVE, r.at + glam::Vec3::new(2.0, 0.0, 2.0));
    let rate = support::tick_rate(&mut r.server);
    r.server.step(3 * rate).unwrap();
    let before = r.hive(hive);
    assert!(before.honey >= 2, "its timer runs: {before:?}");
    assert_eq!(before.caught_up, 0, "nothing came back yet");
    let id = support::durable(&mut r.server, hive);
    // The world credits the time the server was off, up to an hour.
    r.server
        .with_world(|world| {
            use manifold_engine::world::{GameRules, RuleScope, RuleValue};
            world
                .resource_mut::<GameRules>()
                .set(
                    RuleScope::World,
                    GameRules::OFFLINE_CREDIT,
                    RuleValue::Int(1),
                )
                .unwrap();
        })
        .unwrap();
    r.server.step(2).unwrap();
    let saved = r.hive(hive);
    r.no_problems();

    let off = std::time::Duration::from_secs(10);
    let mut r = r.restart_after(off);
    let hive = r.by_id(id).expect("the hive was saved");
    // Its catch-up runs at the walk after the restore, before its timer.
    r.server.step(2).unwrap();
    let back = r.hive(hive);
    eprintln!("saved {saved:?}, back {back:?}");
    assert_eq!(back.caught_up, 1, "its catch-up ran once: {back:?}");
    assert!(
        back.away >= off.as_secs_f64(),
        "away is at least the time off: {back:?}"
    );
    // A run a second: at least one for each whole second off, as many as the time
    // away holds, and the runs are made up at once.
    assert!(
        back.missed >= off.as_secs() as i64 - 1 && back.missed as f64 <= back.away + 1.0,
        "the runs its timer missed: {back:?}"
    );
    assert!(
        back.honey >= saved.honey + back.missed,
        "{saved:?} {back:?}"
    );
    // It goes on, and hears no second catch-up.
    r.server.step(3 * rate).unwrap();
    let later = r.hive(hive);
    assert_eq!(later.caught_up, 1, "once: {later:?}");
    assert!(later.honey > back.honey, "its timer goes on: {later:?}");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_hive_spawned_now_hears_no_catch_up() {
    let mut r = rig();
    let hive = support::spawn(&mut r.server, HIVE, r.at + glam::Vec3::new(2.0, 0.0, 2.0));
    let rate = support::tick_rate(&mut r.server);
    r.server.step(2 * rate).unwrap();
    assert_eq!(r.hive(hive).caught_up, 0);
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// Put `entity` to sleep or wake it, as the AI's LOD pass does (`Dormant`).
fn set_asleep(server: &mut Server, entity: u64, asleep: bool) {
    server
        .with_world(move |world| {
            let e = manifold_ecs::Entity::from_bits(entity).expect("an entity");
            {
                let mut s = world.structural();
                if asleep {
                    s.sleep(e);
                } else {
                    s.wake(e);
                }
            }
            world.flush(manifold_ecs::Cause::Console);
        })
        .unwrap();
}

/// H7: a hive put to sleep stands still, and catches up once when it wakes.
#[test]
fn a_sleeping_hive_catches_up_when_it_wakes() {
    let mut r = rig();
    let hive = support::spawn(&mut r.server, HIVE, r.at + glam::Vec3::new(2.0, 0.0, 2.0));
    let rate = support::tick_rate(&mut r.server);
    r.server.step(3 * rate).unwrap();
    let before = r.hive(hive);
    assert!(before.honey >= 2, "its timer runs: {before:?}");

    set_asleep(&mut r.server, hive, true);
    r.server.step(1).unwrap();
    let asleep = r.hive(hive);
    let nap = 5;
    r.server.step(nap * rate).unwrap();
    let still = r.hive(hive);
    assert_eq!(still.honey, asleep.honey, "its timer stands still asleep");
    assert_eq!(still.caught_up, 0, "no catch-up while it sleeps");

    set_asleep(&mut r.server, hive, false);
    r.server.step(2).unwrap();
    let back = r.hive(hive);
    eprintln!("asleep {asleep:?}, back {back:?}");
    assert_eq!(back.caught_up, 1, "its catch-up ran once: {back:?}");
    assert!(
        back.away >= nap as f64 && back.away <= nap as f64 + 1.0,
        "away is the time asleep: {back:?}"
    );
    assert!(
        back.missed >= nap as i64 - 1 && back.missed <= nap as i64 + 1,
        "the runs its timer missed asleep: {back:?}"
    );
    assert!(
        back.honey >= still.honey + back.missed,
        "{still:?} {back:?}"
    );
    r.server.step(3 * rate).unwrap();
    let later = r.hive(hive);
    assert_eq!(later.caught_up, 1, "once: {later:?}");
    assert!(later.honey > back.honey, "its timer goes on: {later:?}");
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// B5: the hive on a player's body hears the time its player was away, once, when
/// they join again.
#[test]
fn a_hive_on_a_players_body_catches_up_when_they_rejoin() {
    let Rig {
        mut server,
        _player: mut ada,
        _session,
        tmp,
        ..
    } = rig_with(&[HIVE, HIVE_PUBLIC]);
    let rate = support::tick_rate(&mut server);
    let body = ada
        .player_id()
        .and_then(|id| support::body_of(&mut server, id))
        .expect("ada's body");
    server.step(3 * rate).unwrap();
    let read = |server: &mut Server, body: u64| {
        let b = support::part_or_none(server, body, HIVE_PUBLIC).expect("a hive on the body");
        let mut at = 0;
        Hive {
            honey: support::int_at(&b, &mut at),
            caught_up: support::int_at(&b, &mut at),
            missed: support::int_at(&b, &mut at),
            away: support::f64_at(&b, &mut at),
        }
    };
    let before = read(&mut server, body);
    assert!(before.honey >= 2, "its timer runs on the body: {before:?}");
    assert_eq!(before.caught_up, 0, "a first join hears nothing");
    let lasting = support::durable(&mut server, body);

    let identity = ada.identity();
    ada.leave();
    for _ in 0..400 {
        if !support::alive(&mut server, body) {
            break;
        }
        server.step(1).unwrap();
    }
    assert!(!support::alive(&mut server, body), "her body left with her");
    let away = 5;
    server.step(away * rate).unwrap();

    let mut back = server.join_as("ada", &identity).expect("ada joins again");
    let mut body = None;
    for _ in 0..400 {
        body = back
            .player_id()
            .and_then(|id| support::body_of(&mut server, id));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut back], 1).unwrap();
    }
    let body = body.expect("her body is back");
    assert_eq!(
        support::durable(&mut server, body),
        lasting,
        "the same body"
    );
    server.step_with(&mut [&mut back], 2).unwrap();
    let again = read(&mut server, body);
    eprintln!("before {before:?}, back {again:?}");
    assert_eq!(again.caught_up, 1, "its catch-up ran once: {again:?}");
    assert!(
        again.away >= away as f64,
        "away is at least the time she was gone: {again:?}"
    );
    assert!(
        again.missed >= away as i64 - 1 && again.missed as f64 <= again.away + 1.0,
        "the runs its timer missed: {again:?}"
    );
    server.step_with(&mut [&mut back], 3 * rate).unwrap();
    let later = read(&mut server, body);
    assert_eq!(later.caught_up, 1, "once: {later:?}");
    assert!(later.honey > again.honey, "its timer goes on: {later:?}");
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    back.leave();
    server.shutdown().unwrap();
    drop(tmp);
}

const FIELD_PUBLIC: &str = "patina-catchup:field--public";

/// The default world's carrier.
fn world_carrier(server: &mut Server) -> u64 {
    server
        .with_world(|world| {
            world
                .hecs_ref()
                .query::<(
                    &manifold_ecs::Tracked<manifold_engine::scope_carrier::ScopeCarrier>,
                    &manifold_engine::InWorldSpace,
                )>()
                .iter()
                .find(|(_, (c, space))| {
                    c.get().0 == manifold_engine::scope_carrier::Scope::World
                        && space.0 == manifold_world::WorldSpaceId::DEFAULT
                })
                .map(|(e, _)| manifold_ecs::Entity(e).to_bits())
        })
        .unwrap()
        .expect("the default world has a carrier")
}

/// The field's (starts, laid), once its synced part is there.
fn field(server: &mut Server) -> Option<(i64, i64)> {
    let carrier = world_carrier(server);
    let b = support::part_or_none(server, carrier, FIELD_PUBLIC)?;
    let mut at = 0;
    Some((support::int_at(&b, &mut at), support::int_at(&b, &mut at)))
}

/// Step until the field has laid its stone, at most `limit` ticks.
fn until_laid(server: &mut Server, limit: u32) -> Option<(i64, i64)> {
    for _ in 0..limit {
        if let Some(f) = field(server)
            && f.1 >= 1
        {
            return Some(f);
        }
        server.step(1).unwrap();
    }
    field(server)
}

/// World start: a world's start that spawns near where players arrive runs once
/// its ground is loaded, so nothing is refused and nothing is retried.
#[test]
fn a_world_starts_once_its_ground_is_loaded() {
    let mut r = rig();
    let rate = support::tick_rate(&mut r.server);
    let laid = until_laid(&mut r.server, 5 * rate);
    assert_eq!(laid, Some((1, 1)), "one start, one stone");
    r.server.step(2 * rate).unwrap();
    assert_eq!(field(&mut r.server), Some((1, 1)), "and no second start");
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// The same with no player: nobody's view loads the ground, and the engine loads it
/// for the start.
#[test]
fn a_world_nobody_entered_still_starts() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(&tmp.path().join(PACK), PACK, &[], true);
    let booted = ModTest::at(tmp.path().join(MOD))
        .with_dev_mod(tmp.path().join(PACK))
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let rate = support::tick_rate(&mut server);
    let laid = until_laid(&mut server, 10 * rate);
    assert_eq!(
        laid,
        Some((1, 1)),
        "one start, one stone, with nobody there"
    );
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    server.shutdown().unwrap();
    drop(session);
}
