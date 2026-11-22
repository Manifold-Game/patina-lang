//! A component's catch-up when its entity comes back (B5, H7's half that needs no
//! dormancy; catchup-countdown): the test mod `tests/mods/patina-catchup`, a hive
//! saved with the world whose `on every 1s` makes honey and whose
//! `on catch_up(missed, away)` records what it hears.
//!
//! - `a_hive_catches_up_after_the_server_was_off`: the hive's timer runs, the world
//!   credits server-off time (`manifold:offline-credit`), and the server is off for
//!   ten seconds. When the hive comes back its catch-up runs once, before its timer:
//!   `away` is at least the ten seconds, and `missed` at least the runs of its timer
//!   in them, which it adds to its honey.
//! - `a_hive_spawned_now_hears_no_catch_up`: a hive that never left hears nothing.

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
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(&tmp.path().join(PACK), PACK, &[], true);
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
