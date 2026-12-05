//! Proofs of decided catch-up rules no test named yet (`docs/decisions.md`,
//! Creatures: catch-ups), on the hive of `tests/mods/patina-catchup` as
//! `catch_up.rs` runs it.
//!
//! - `a_rejoins_away_counts_the_credited_server_off_time`: every body carries the
//!   hive; the world credits server-off time; Ada leaves, the server is off for six
//!   seconds, and she joins again as herself: the hive on her body hears an `away` of
//!   at least the time she was gone with the server off in it, once.
//! - `a_hive_saved_asleep_counts_its_sleep_before_the_save`: a hive put to sleep is
//!   saved asleep and the server is off: restored, its catch-up's `away` holds the
//!   sleep before the save as well as the time off, and it is heard once, never again
//!   as a waking.

mod support;

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack};

const MOD: &str = "patina-catchup";
const PACK: &str = "patina-e2e-catchup";
const HIVE: &str = "patina-catchup:hive";
const HIVE_PUBLIC: &str = "patina-catchup:hive--public";

/// Serve the mods built under `tmp`, the world saved there, with the player `join`
/// lets in; wait for their body.
fn serve(tmp: &std::path::Path, join: impl FnOnce(&mut Server) -> Client) -> (Server, Client, u64) {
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
    let mut player = join(&mut server);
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
    let body = body.expect("the player's body");
    server.step_with(&mut [&mut player], 20).unwrap();
    (server, player, body)
}

/// The mod and a player pack whose bodies carry `parts`, built under a new folder.
fn built(parts: &[&str]) -> (tempfile::TempDir, Session) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(&tmp.path().join(PACK), PACK, parts, true);
    (tmp, session)
}

/// What the hive's synced part holds.
#[derive(Debug, PartialEq)]
struct Hive {
    honey: i64,
    caught_up: i64,
    missed: i64,
    away: f64,
}

fn hive(server: &mut Server, entity: u64) -> Hive {
    let b = support::part_or_none(server, entity, HIVE_PUBLIC).expect("a hive");
    let mut at = 0;
    Hive {
        honey: support::int_at(&b, &mut at),
        caught_up: support::int_at(&b, &mut at),
        missed: support::int_at(&b, &mut at),
        away: support::f64_at(&b, &mut at),
    }
}

/// The world credits the time the server is off, up to an hour.
fn credit_server_off(server: &mut Server) {
    server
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
}

fn by_id(server: &mut Server, id: u64) -> Option<u64> {
    server
        .with_world(move |world| {
            manifold_engine::entity_identity::resolve(world, id).map(|e| e.to_bits())
        })
        .unwrap()
}

fn no_problems(server: &mut Server) {
    assert!(
        support::problems(server).is_empty(),
        "{:#?}",
        support::notices(server)
    );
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

/// A player rejoining is their body reloading: `away` is the play time since their
/// record was captured and the credited server-off time [catch-ups; decided under the
/// owner's delegation, 2026-12-04].
#[test]
fn a_rejoins_away_counts_the_credited_server_off_time() {
    let (tmp, _session) = built(&[HIVE, HIVE_PUBLIC]);
    let (mut server, ada, body) = serve(tmp.path(), |s| s.join("ada").expect("ada joins"));
    let rate = support::tick_rate(&mut server);
    credit_server_off(&mut server);
    server.step(3 * rate).unwrap();
    let before = hive(&mut server, body);
    assert!(before.honey >= 2, "its timer runs on the body: {before:?}");
    assert_eq!(before.caught_up, 0, "a first join hears nothing");
    let lasting = support::durable(&mut server, body);

    // Ada leaves; her record is captured; the server goes off.
    let identity = ada.identity();
    ada.leave();
    for _ in 0..400 {
        if !support::alive(&mut server, body) {
            break;
        }
        server.step(1).unwrap();
    }
    assert!(!support::alive(&mut server, body), "her body left with her");
    let played = 2;
    server.step(played * rate).unwrap();
    no_problems(&mut server);
    server.shutdown().unwrap();
    let off = std::time::Duration::from_secs(6);
    std::thread::sleep(off);

    // She joins again as herself.
    let (mut server, _back, body) = serve(tmp.path(), |s| {
        s.join_as("ada", &identity).expect("ada joins again")
    });
    assert_eq!(
        support::durable(&mut server, body),
        lasting,
        "the same body"
    );
    server.step(2).unwrap();
    let again = hive(&mut server, body);
    eprintln!("before {before:?}, back {again:?}");
    assert_eq!(again.caught_up, 1, "its catch-up ran once: {again:?}");
    assert!(
        again.away >= off.as_secs_f64() + played as f64,
        "away holds the time played and the credited time off: {again:?}"
    );
    server.step(2 * rate).unwrap();
    assert_eq!(hive(&mut server, body).caught_up, 1, "once");
    no_problems(&mut server);
    server.shutdown().unwrap();
}

/// A component saved asleep is saved with its sleep's stamp: restored, its `away`
/// counts the time it slept before the save too; and it is heard once, never also as
/// a waking [catch-ups; decided under the owner's delegation, 2026-12-04].
#[test]
fn a_hive_saved_asleep_counts_its_sleep_before_the_save() {
    let (tmp, _session) = built(&[]);
    let (mut server, player, at) = {
        let (mut s, p, body) = serve(tmp.path(), |s| s.join("ada").expect("ada joins"));
        let at = support::position(&mut s, body);
        (s, p, at)
    };
    let h = support::spawn(&mut server, HIVE, at + glam::Vec3::new(2.0, 0.0, 2.0));
    let rate = support::tick_rate(&mut server);
    credit_server_off(&mut server);
    server.step(3 * rate).unwrap();
    let id = support::durable(&mut server, h);

    set_asleep(&mut server, h, true);
    server.step(1).unwrap();
    let nap = 4;
    server.step(nap * rate).unwrap();
    let asleep = hive(&mut server, h);
    assert_eq!(asleep.caught_up, 0, "no catch-up while it sleeps");
    no_problems(&mut server);
    drop(player);
    server.shutdown().unwrap();
    let off = std::time::Duration::from_secs(6);
    std::thread::sleep(off);

    let (mut server, _player, _body) = serve(tmp.path(), |s| s.join("ada").expect("ada joins"));
    let h = by_id(&mut server, id).expect("the hive was saved");
    server.step(2).unwrap();
    let back = hive(&mut server, h);
    eprintln!("asleep {asleep:?}, back {back:?}");
    assert_eq!(back.caught_up, 1, "its catch-up ran once: {back:?}");
    assert!(
        back.away >= off.as_secs_f64() + nap as f64,
        "away holds its sleep before the save and the time off: {back:?}"
    );
    // Woken now (as the LOD pass would), it hears no second catch-up.
    set_asleep(&mut server, h, false);
    server.step(2 * rate).unwrap();
    assert_eq!(hive(&mut server, h).caught_up, 1, "never also heard waking");
    no_problems(&mut server);
    server.shutdown().unwrap();
}
