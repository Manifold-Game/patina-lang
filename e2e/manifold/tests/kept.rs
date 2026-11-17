//! An entity kept across a `wait`, through a save, a restart and a load, in a
//! headless Manifold server: the test mod `tests/mods/patina-kept`, one world
//! component (`watch.pta`) written with nothing newer than rung 8.
//!
//! The call belongs to the world's carrier, whose paused calls this engine saves.
//! It keeps the thing a player looked at, waits three seconds and removes it. The
//! world is saved and the server started again inside those three seconds, where the
//! same thing has another handle.
//!
//! From rung 9 a paused call keeps an entity's lasting id alone and finds its handle
//! again each time it goes on, so the thing that was looked at is the thing removed.
//! Before rung 9 the frame kept the handle of the session that paused it and used
//! it: this test and its mod, laid over that compiler, fail here (what it did is in
//! `docs/slice-9-report.md`). Everything this file uses of `support` is older than
//! rung 9, so it can be.

mod support;

use manifold_ecs::{Entity, Tracked};
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use manifold_player::components::{Pitch, Position, Yaw};
use support::{Session, copy_sources, player_pack};

const MOD: &str = "patina-kept";
const PACK: &str = "patina-kept-pack";
const WATCH: &str = "patina-kept:watch";
const WATCH_PUBLIC: &str = "patina-kept:watch--public";

/// Serve the mod built under `tmp`, its world saved under it too, and join a
/// player: the server, the player and their body.
fn serve(tmp: &std::path::Path) -> (Server, Client, u64) {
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
    (server, ada, body)
}

/// Turn the player's view, as the server holds it, to `target`.
fn look_at(server: &mut Server, body: u64, target: glam::Vec3) {
    server
        .with_world(move |world| {
            let body = Entity::from_bits(body).unwrap();
            let hecs = world.hecs_ref();
            let feet = hecs.get::<&Tracked<Position>>(body.0).unwrap().get().0;
            let dir = (target - (feet + glam::Vec3::new(0.0, 1.6, 0.0))).normalize();
            let (yaw, pitch) = (-dir.x.atan2(-dir.z), dir.y.asin());
            *hecs.get::<&mut Tracked<Yaw>>(body.0).unwrap().get_mut(0) = Yaw(yaw);
            *hecs.get::<&mut Tracked<Pitch>>(body.0).unwrap().get_mut(0) = Pitch(pitch);
        })
        .unwrap();
}

/// The world's carrier: the entity carrying the watch.
fn carrier(server: &mut Server) -> u64 {
    server
        .with_world(|world| {
            let id = patina_manifold::decls::type_id(WATCH);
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
        .expect("the world's carrier")
}

/// The watch's `held` and `hits`.
fn watch(server: &mut Server) -> (i64, i64) {
    let carrier = carrier(server);
    let b = support::part(server, carrier, WATCH_PUBLIC);
    let mut at = 0;
    let held = support::int_at(&b, &mut at);
    (held, support::int_at(&b, &mut at))
}

fn by_id(server: &mut Server, id: u64) -> Option<u64> {
    server
        .with_world(move |world| {
            manifold_engine::entity_identity::resolve(world, id).map(|e| e.to_bits())
        })
        .unwrap()
}

#[test]
fn an_entity_kept_across_a_wait_survives_a_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the watch compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[], true);
    support::write(
        &pack,
        "data/archetypes/ghost.ron",
        &format!(
            r#"Archetype(id: "{PACK}:ghost", persistence: Session,
    components: {{ "manifold-sim:position": () }})
"#
        ),
    );

    let (mut server, ada, body) = serve(tmp.path());
    let at = support::position(&mut server, body);
    // Things that are not saved come first, so the dummy's handle in this session
    // is not the one it gets when the world is loaded without them.
    for i in 0..5 {
        let aside = at + glam::Vec3::new(12.0 + i as f32, 0.0, 12.0);
        support::spawn(&mut server, &format!("{PACK}:ghost"), aside);
    }
    let stands = at + glam::Vec3::new(0.0, 0.0, -5.0);
    let dummy = support::spawn(&mut server, &format!("{MOD}:dummy"), stands);
    server.step(2).unwrap();
    let dummy_id = support::durable(&mut server, dummy);

    // The player looks at the dummy; the watch sees it and keeps it.
    for _ in 0..200 {
        look_at(&mut server, body, stands + glam::Vec3::new(0.0, 0.5, 0.0));
        server.step(1).unwrap();
        if watch(&mut server).0 == 1 {
            break;
        }
    }
    assert_eq!(
        watch(&mut server),
        (1, 0),
        "the watch holds what was looked at"
    );
    assert!(support::alive(&mut server, dummy));
    assert!(
        support::problems(&mut server).is_empty(),
        "{:#?}",
        support::notices(&mut server)
    );

    // Saved, stopped, started again inside the three seconds.
    drop(ada);
    server.shutdown().unwrap();
    let (mut server, _ada, _) = serve(tmp.path());
    let now = by_id(&mut server, dummy_id).expect("the dummy was saved");
    assert_ne!(
        now, dummy,
        "the test wants the dummy's handle to have changed"
    );
    assert_eq!(watch(&mut server), (1, 0), "the watch was saved as it was");
    let old_handle_is_now = server
        .with_world(move |world| {
            let e = Entity::from_bits(dummy).unwrap();
            world
                .hecs_ref()
                .contains(e.0)
                .then(|| manifold_engine::entity_identity::durable_id(world, e))
        })
        .unwrap();

    // The paused call goes on.
    let rate = support::tick_rate(&mut server);
    server.step(rate * 4).unwrap();
    let (held, hits) = watch(&mut server);
    let dummy_alive = support::alive(&mut server, now);
    let notices = support::notices(&mut server);
    eprintln!(
        "kept: after the restart the dummy (lasting id {dummy_id}) has handle {now:#x}; it had {dummy:#x}, which now names {old_handle_is_now:?} (a lasting id, or nothing). Three seconds on: held {held}, hits {hits}, the dummy is {}; problems: {notices:#?}",
        if dummy_alive { "still there" } else { "gone" },
    );
    assert!(notices.is_empty(), "{notices:#?}");
    assert_eq!(
        (hits, dummy_alive),
        (1, false),
        "the call removed the thing it kept"
    );
    server.shutdown().unwrap();
}
