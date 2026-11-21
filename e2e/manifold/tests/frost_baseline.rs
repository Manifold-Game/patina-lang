//! Rung 7's engine piece for the baseline staff: the server-only frost staff of
//! `examples/scripts/12-frost-staff/frost_staff.pta`, as written, end to end. Its
//! Cooldown (the base library's, standing in as Patina in `tests/mods/patina-frost`)
//! is the engine's reaction cooldown on the caster's body, which server code now
//! reads and starts too (`predicted.cooldown-ready-of`, `start-cooldown-of`), from the
//! player's next input tick, and which reaches the caster's machine by replication.
//!
//! - `the_baseline_staff_end_to_end`: a staff stands in the world; its caster uses
//!   it, looking at another player 3 m off: the target is slowed and the caster
//!   hastened (the Effects stand-in counts what it is given), the cast sound plays
//!   and the recharge starts on the caster's body; a second use at once is refused
//!   ("The staff is still recharging."), and a third, a second later, casts again.
//!   Aimed at nothing, the staff says so.

mod support;

use std::sync::Arc;

use manifold_ecs::{Entity, VoxelWorld};
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, repo};

const MOD_ID: &str = "patina-frost";
const EFFECTS_PUBLIC: &str = "patina-frost:effects--public";
const COOLDOWN: &str = "patina-frost:cooldown";

fn body_of(server: &mut Server, player: u64) -> (u64, glam::Vec3) {
    server
        .with_world(move |world| {
            let e = world
                .resource::<manifold_server_state::connection_set::ConnectionSet>()
                .player_entity(player)
                .expect("the body");
            let at = world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<manifold_player::components::Position>>(e)
                .unwrap()
                .get()
                .0;
            (Entity(e).to_bits(), at)
        })
        .unwrap()
}

fn applied(server: &mut Server, entity: u64) -> i64 {
    let bytes = server
        .with_world(move |world| {
            world
                .hecs_ref()
                .get::<&manifold_engine::DynComponents>(Entity::from_bits(entity).unwrap().0)
                .ok()
                .and_then(|c| {
                    c.get_bytes(patina_manifold::decls::type_id(EFFECTS_PUBLIC))
                        .map(<[u8]>::to_vec)
                })
                .unwrap_or_default()
        })
        .unwrap();
    let (mut v, mut shift, mut at) = (0u64, 0, 0);
    loop {
        let x = bytes[at];
        at += 1;
        v |= u64::from(x & 0x7f) << shift;
        shift += 7;
        if x & 0x80 == 0 {
            break;
        }
    }
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

/// The staff's recharge as the caster's body holds it (the engine's reaction
/// cooldown, keyed in the mod's names, which the host keeps under the mod's id): the
/// input tick it ends at and its length. `None` when the body holds none.
fn recharge(server: &mut Server, caster: u64) -> Option<manifold_gameplay::reaction::Cooldown> {
    server
        .with_world(move |world| {
            let e = Entity::from_bits(caster).unwrap().0;
            let key = manifold_gameplay::reaction::CooldownKey::of(COOLDOWN);
            world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<manifold_gameplay::reaction::ReactionCooldowns>>(e)
                .ok()
                .and_then(|c| c.get().get(key))
        })
        .unwrap()
}

/// `n` ticks, the caster sending its input each one (as a game client does: a
/// player's reaction cooldowns count its input ticks). Gives the caster's next input
/// tick, which is the tick a cooldown is asked about.
fn steps(server: &mut Server, caster: &mut Client, target: &mut Client, n: u32) -> u64 {
    let mut sent = 0;
    for _ in 0..n {
        sent = caster.send_input(manifold_net_protocol::protocol::input::InputFrame::default());
        server.step_with(&mut [caster, target], 1).unwrap();
    }
    sent + 1
}

fn use_staff(server: &mut Server, clients: &mut [&mut Client], user: u64, staff: u64) {
    server
        .with_world(move |world| {
            manifold_server_state::interaction::use_entity(
                world,
                Entity::from_bits(user).unwrap(),
                Entity::from_bits(staff).unwrap(),
                0,
                manifold_ai::api::entity::InteractKind::Used,
                None,
                0,
            );
        })
        .unwrap();
    server.step_with(clients, 3).unwrap();
}

fn told(client: &Client) -> Vec<String> {
    client.messages().iter().map(|m| m.text.clone()).collect()
}

/// Whether `told` is the texts `words`, in order, each the mod's message of those
/// words [C11; screens-text-1].
fn told_is(told: &[String], words: &[&str]) -> bool {
    told.len() == words.len() && told.iter().zip(words).all(|(t, w)| support::is_text(t, w))
}

#[test]
fn the_baseline_staff_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    // The example's staff keeps no count, so the test mod's HUD of its casts goes: the
    // build checks every binding of a screen against the scripts.
    std::fs::remove_file(dir.join("assets/ui/hud/staff.ui.ron")).unwrap();
    std::fs::remove_file(dir.join("data/declarations/hud_layers.ron")).unwrap();
    std::fs::write(
        dir.join("scripts/frost_staff.pta"),
        std::fs::read_to_string(repo().join("examples/scripts/12-frost-staff/frost_staff.pta"))
            .unwrap(),
    )
    .unwrap();
    let players = tmp.path().join("patina-e2e-staff");
    // The test's players (a body carrying Effects) and the staff: an entity carrying
    // the staff and its Cooldown, which a player uses.
    player_pack(
        &players,
        "patina-e2e-staff",
        &["patina-frost:effects", "patina-frost:effects--public"],
        true,
    );
    support::write(
        &players,
        "data/archetypes/staff.ron",
        r#"Archetype(id: "patina-e2e-staff:staff", persistence: External,
    components: {
        "manifold-sim:position": (),
        "patina-frost:frost_staff": (),
        "patina-frost:frost_staff--settings": (),
        "patina-frost:cooldown": (),
        "patina-frost:cooldown--settings": (),
    })
"#,
    );
    Session::open(
        &dir,
        &[repo().join("tests/mods/base-standins"), players.clone()],
    )
    .build()
    .unwrap_or_else(|e| panic!("the baseline staff compiles: {e:#?}"));
    let booted = ModTest::at(&dir)
        .with_dev_mod(repo().join("tests/mods/base-standins"))
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block("patina-e2e-staff:floor"),
        )
        .expect("a session");
    let mut caster = server.join("Caster").expect("the caster joins");
    let mut target = server.join("Target").expect("the target joins");
    server
        .step_with(&mut [&mut caster, &mut target], 40)
        .unwrap();
    let (me, at) = body_of(&mut server, caster.player_id().unwrap());
    let (them, _) = body_of(&mut server, target.player_id().unwrap());
    // The target stands 3 m ahead of the caster's view; the staff beside them.
    let ahead = manifold_player::forward(0.0, 0.0) * 3.0;
    server
        .with_world(move |world: &mut VoxelWorld| {
            let e = Entity::from_bits(them).unwrap().0;
            let mut p = world
                .hecs_ref()
                .get::<&mut manifold_ecs::Tracked<manifold_player::components::Position>>(e)
                .unwrap();
            let tick = p.changed_tick();
            *p.get_mut(tick + 1) = manifold_player::components::Position(at + ahead);
        })
        .unwrap();
    let staff = server
        .with_world(move |world: &mut VoxelWorld| {
            let templates = Arc::clone(
                &world.resource::<Arc<manifold_engine::archetype::ArchetypeTemplates>>(),
            );
            let id = templates.id("patina-e2e-staff:staff").expect("the staff");
            let params = manifold_engine::archetype::SpawnParams {
                position: at + glam::Vec3::new(1.0, 0.0, 0.0),
                ..Default::default()
            };
            manifold_engine::archetype::spawn_archetype(world, id, params)
                .expect("the staff spawns")
                .to_bits()
        })
        .unwrap();
    let next = steps(&mut server, &mut caster, &mut target, 10);
    assert_eq!(
        recharge(&mut server, me),
        None,
        "no recharge is held before the first cast"
    );

    // The cast: the target slowed, the caster hastened, the recharge started.
    use_staff(&mut server, &mut [&mut caster, &mut target], me, staff);
    assert_eq!(applied(&mut server, them), 1, "the target was slowed");
    assert_eq!(applied(&mut server, me), 1, "the caster was hastened");
    let held = recharge(&mut server, me).expect("the caster's body holds the recharge");
    assert!(
        held.running(next),
        "the recharge runs on the caster's body, at its next input tick ({next}): {held:?}"
    );
    assert_eq!(
        held.ticks,
        support::tick_rate(&mut server),
        "and is the Cooldown's one second long"
    );
    // The cast's sound, `base:frost_cast`, is heard 16 m around the staff: by the
    // caster and by the target 3 m off, once each.
    let cast = server
        .sound_event_id("base:frost_cast")
        .unwrap()
        .expect("the cast is a sound event");
    let casts_heard = |c: &Client| c.sound_events().iter().filter(|s| s.event == cast).count();
    assert_eq!(
        (casts_heard(&caster), casts_heard(&target)),
        (1, 1),
        "the cast sound played, once for each of them"
    );
    assert_eq!(
        (caster.sound_events().len(), target.sound_events().len()),
        (1, 1),
        "and no other sound"
    );

    // At once again: refused, and nothing applied.
    use_staff(&mut server, &mut [&mut caster, &mut target], me, staff);
    assert_eq!(applied(&mut server, them), 1);
    assert_eq!(applied(&mut server, me), 1);
    assert!(
        told_is(&told(&caster), &["The staff is still recharging."]),
        "the caster is told, and nothing else: {:?}",
        told(&caster)
    );
    assert!(told(&target).is_empty(), "the target is told nothing");
    assert_eq!(
        (casts_heard(&caster), casts_heard(&target)),
        (1, 1),
        "a refused cast makes no sound"
    );

    // A second and more later (the recharge is a second): it has run out, and the
    // staff casts again.
    let next = steps(&mut server, &mut caster, &mut target, 50);
    assert!(
        recharge(&mut server, me).is_none_or(|c| !c.running(next)),
        "the recharge has run out by input tick {next}"
    );
    use_staff(&mut server, &mut [&mut caster, &mut target], me, staff);
    assert_eq!(
        applied(&mut server, them),
        2,
        "cast again after the recharge"
    );
    assert_eq!(applied(&mut server, me), 2);
    assert_eq!((casts_heard(&caster), casts_heard(&target)), (2, 2));

    // Aimed at nothing (the target stepped away): the staff says so.
    server
        .with_world(move |world: &mut VoxelWorld| {
            let e = Entity::from_bits(them).unwrap().0;
            let mut p = world
                .hecs_ref()
                .get::<&mut manifold_ecs::Tracked<manifold_player::components::Position>>(e)
                .unwrap();
            let tick = p.changed_tick();
            *p.get_mut(tick + 1) =
                manifold_player::components::Position(at + glam::Vec3::new(40.0, 0.0, 40.0));
        })
        .unwrap();
    steps(&mut server, &mut caster, &mut target, 50);
    use_staff(&mut server, &mut [&mut caster, &mut target], me, staff);
    assert!(
        told_is(
            &told(&caster),
            &["The staff is still recharging.", "Nothing in range."]
        ),
        "the caster is told so: {:?}",
        told(&caster)
    );
    assert_eq!(applied(&mut server, them), 2);
    assert_eq!(applied(&mut server, me), 2, "nobody was hastened either");
    assert_eq!(
        casts_heard(&caster),
        2,
        "and a cast at nothing makes no sound"
    );
    server.shutdown().unwrap();
}
