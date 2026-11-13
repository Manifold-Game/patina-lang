//! Rung 3 end to end, in a headless Manifold server: the coin and the coin purse of
//! `examples/scripts/02-coin`, as the test mod `tests/mods/patina-coin` (its stand-in
//! sound from `tests/mods/test-patina`), in a development session with two players.
//!
//! 1. Touching a coin adds its value to the toucher's purse (`player.CoinPurse.earn`
//!    mints the coins, `deposit` merges them into the `sync(owner)` balance), plays
//!    the pickup sound and despawns the coin. The balance's mirror replicates to its
//!    owner's client only: the other player's client is never sent it.
//! 2. A wishing well spends a coin through `withdraw` (`try balance.split`), matched
//!    on success and `.not_enough`; a player with none is refused and keeps nothing.
//! 3. A live code edit and a live setting edit (a coin's `value`) keep the state.
//! 4. No script problems.

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use manifold_ecs::{Entity, VoxelWorld};
use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, repo};

const MOD_ID: &str = "patina-coin";
const OWNER_PART: &str = "patina-coin:coin_purse--owner";
const COIN_SETTINGS: &str = "patina-coin:coin--settings";

fn varint(b: &[u8], at: &mut usize) -> u64 {
    let (mut v, mut shift) = (0u64, 0);
    loop {
        let x = b[*at];
        *at += 1;
        v |= u64::from(x & 0x7f) << shift;
        shift += 7;
        if x & 0x80 == 0 {
            return v;
        }
    }
}

fn reloads(server: &Server) -> usize {
    server
        .log()
        .iter()
        .filter(|r| {
            r.message.contains("reloaded `patina-coin`") && r.message.starts_with("code watch")
        })
        .count()
}

fn wait_for_reload(server: &mut Server, n: usize) -> Duration {
    let started = Instant::now();
    while reloads(server) < n {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "no reload: {:#?}",
            server.warnings()
        );
        server.step(1).unwrap();
        std::thread::sleep(Duration::from_millis(20));
    }
    started.elapsed()
}

fn problems(server: &mut Server) -> Vec<String> {
    server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptFeedLog>()
                .problems()
                .map(|p| p.notice())
                .collect()
        })
        .unwrap()
}

/// Every player's body, in entity order, with where it stands.
fn bodies(server: &mut Server) -> Vec<(u64, glam::Vec3)> {
    server
        .with_world(|world| {
            let mut out: Vec<(u64, glam::Vec3)> = world
                .hecs_ref()
                .query::<(
                    &manifold_server_state::ControlledBy,
                    &manifold_ecs::Tracked<manifold_player::components::Position>,
                )>()
                .iter()
                .map(|(e, (_, p))| (Entity(e).to_bits(), p.get().0))
                .collect();
            out.sort_by_key(|(e, _)| *e);
            out
        })
        .unwrap()
}

fn spawn(server: &mut Server, archetype: &'static str, at: glam::Vec3) -> u64 {
    server
        .with_world(move |world: &mut VoxelWorld| {
            let templates = Arc::clone(
                &world.resource::<Arc<manifold_engine::archetype::ArchetypeTemplates>>(),
            );
            let id = templates.id(archetype).expect("the archetype");
            let params = manifold_engine::archetype::SpawnParams {
                position: at,
                ..Default::default()
            };
            manifold_engine::archetype::spawn_archetype(world, id, params)
                .expect("it spawns")
                .to_bits()
        })
        .unwrap()
}

fn alive(server: &mut Server, entity: u64) -> bool {
    server
        .with_world(move |world| {
            Entity::from_bits(entity).is_some_and(|e| world.hecs_ref().contains(e.0))
        })
        .unwrap()
}

/// The purse's balance, as its owner-synced mirror holds it.
fn balance(server: &mut Server, body: u64) -> u64 {
    let bytes = server
        .with_world(move |world| {
            world
                .get_component::<manifold_engine::DynComponents>(Entity::from_bits(body).unwrap())
                .ok()
                .and_then(|c| {
                    c.get_bytes(patina_manifold::decls::type_id(OWNER_PART))
                        .map(<[u8]>::to_vec)
                })
                .unwrap_or_default()
        })
        .unwrap();
    if bytes.is_empty() {
        return 0;
    }
    varint(&bytes, &mut 0)
}

/// A player's use of the well, as the interaction system decides one.
fn use_well(server: &mut Server, user: u64, well: u64) {
    server
        .with_world(move |world| {
            manifold_server_state::interaction::use_entity(
                world,
                Entity::from_bits(user).unwrap(),
                Entity::from_bits(well).unwrap(),
                0,
                manifold_ai::api::entity::InteractKind::Used,
                None,
                0,
            );
        })
        .unwrap();
}

/// Set a placed coin's `value`, as an editor does.
fn set_value(server: &mut Server, coin: u64, value: i64) {
    server
        .with_world(move |world| {
            let id = manifold_engine::entity_identity::durable_id(
                world,
                Entity::from_bits(coin).unwrap(),
            );
            let batch = manifold_server_state::settings::SettingsBatch {
                editor: manifold_server_state::settings::Editor::Host,
                edits: vec![manifold_server_state::settings::SettingEdit {
                    entity: id,
                    component: COIN_SETTINGS.into(),
                    field: 0,
                    change: manifold_server_state::settings::SettingChange::Set(
                        manifold_engine::dyn_value::DynScalar::I64(value),
                    ),
                    expect: None,
                }],
            };
            format!(
                "{:?}",
                manifold_server_state::settings::apply(world, &batch)
            )
        })
        .map(|r| eprintln!("set value: {r}"))
        .unwrap();
}

/// Move an entity to `at`.
fn place(server: &mut Server, entity: u64, at: glam::Vec3) {
    server
        .with_world(move |world| {
            if let Ok(mut p) = world.hecs_ref().get::<&mut manifold_ecs::Tracked<
                manifold_player::components::Position,
            >>(Entity::from_bits(entity).unwrap().0)
            {
                p.get_mut_unattributed().0 = at;
            }
        })
        .unwrap();
}

/// Move an entity to where another stands.
fn move_to(server: &mut Server, entity: u64, onto: u64) {
    server
        .with_world(move |world| {
            let at = world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<manifold_player::components::Position>>(
                    Entity::from_bits(onto).unwrap().0,
                )
                .map(|p| p.get().0)
                .unwrap();
            if let Ok(mut p) = world.hecs_ref().get::<&mut manifold_ecs::Tracked<
                manifold_player::components::Position,
            >>(Entity::from_bits(entity).unwrap().0)
            {
                p.get_mut_unattributed().0 = at;
            }
        })
        .unwrap();
}

#[test]
fn the_coin_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    let content = repo().join("tests/mods/test-patina");
    let mut session = Session::open(&dir, std::slice::from_ref(&content));
    let purse = session.file("coin_purse.pta");
    session
        .save("coin_purse.pta", &purse)
        .expect("the coin compiles");

    let players = tmp.path().join("patina-e2e-player");
    player_pack(
        &players,
        "patina-e2e-player",
        &["patina-coin:coin_purse", "patina-coin:coin_purse--owner"],
        false,
    );
    let booted = ModTest::at(&dir)
        .with_dev_mod(&content)
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut bo = server.join("bo").expect("bo joins");
    let mut found = Vec::new();
    for _ in 0..400 {
        found = bodies(&mut server);
        if found.len() == 2 {
            break;
        }
        server.step_with(&mut [&mut ada, &mut bo], 1).unwrap();
    }
    assert_eq!(found.len(), 2, "two bodies: {:#?}", server.warnings());
    server
        .step_until(&mut [&mut ada, &mut bo], 2000, |c| {
            c[0].chunk_frames() > 0 && c[1].chunk_frames() > 0
        })
        .expect("both are streamed the world");
    server.step_with(&mut [&mut ada, &mut bo], 5).unwrap();
    let (first, second) = (found[0].0, found[1].0);
    // The players spawn together: the second steps well away from the first.
    place(
        &mut server,
        second,
        found[0].1 + glam::Vec3::new(0.0, 0.0, 12.0),
    );
    server.step_with(&mut [&mut ada, &mut bo], 3).unwrap();
    let found = bodies(&mut server);
    let pickup = server
        .sound_event_id("test:coin_pickup")
        .unwrap()
        .expect("the pickup is a sound event");

    // 1. Touching a coin earns its value; only the owner is sent the balance.
    let coin = spawn(
        &mut server,
        "patina-coin:coin",
        found[0].1 + glam::Vec3::new(30.0, 0.0, 0.0),
    );
    server.step_with(&mut [&mut ada, &mut bo], 2).unwrap();
    assert!(
        alive(&mut server, coin),
        "nobody touches a coin out of reach"
    );
    move_to(&mut server, coin, first);
    server.step_with(&mut [&mut ada, &mut bo], 6).unwrap();
    assert!(
        !alive(&mut server, coin),
        "the touched coin despawned: {:?}",
        problems(&mut server)
    );
    assert_eq!(
        balance(&mut server, first),
        1,
        "the first player earned the coin: {:?} {:#?}",
        problems(&mut server),
        server.warnings()
    );
    assert_eq!(
        balance(&mut server, second),
        0,
        "the second touched nothing"
    );
    server.step_with(&mut [&mut ada, &mut bo], 10).unwrap();
    let handle = server
        .component_handle(OWNER_PART)
        .unwrap()
        .expect("the owner part is replicated");
    let (a_seen, b_seen) = (ada.component_values(handle), bo.component_values(handle));
    eprintln!("ada was sent {a_seen:?}; bo was sent {b_seen:?}");
    // One of the two owns the first body: that client is sent 1, the other never is.
    let (owner_seen, other_seen) = if a_seen.iter().any(|(_, b)| b == &vec![1]) {
        (a_seen, b_seen)
    } else {
        (b_seen, a_seen)
    };
    assert_eq!(owner_seen.len(), 1, "a client is sent its own purse only");
    assert_eq!(owner_seen[0].1, vec![1], "its HUD shows 1 coin");
    assert!(
        other_seen.len() <= 1 && other_seen.iter().all(|(_, b)| b == &vec![0]),
        "the other client is never sent that balance: {other_seen:?}"
    );
    let chimes: usize = [&ada, &bo]
        .iter()
        .map(|c| {
            c.sound_events()
                .iter()
                .filter(|s| s.event == pickup)
                .count()
        })
        .sum();
    assert!(
        chimes >= 1,
        "the pickup played at the coin: {:#?}",
        server.warnings()
    );

    // 2. The well spends a coin through `withdraw`, and refuses a player with none.
    let well = spawn(
        &mut server,
        "patina-coin:well",
        found[1].1 + glam::Vec3::new(2.0, 0.0, 0.0),
    );
    server.step_with(&mut [&mut ada, &mut bo], 2).unwrap();
    use_well(&mut server, first, well);
    server.step_with(&mut [&mut ada, &mut bo], 4).unwrap();
    assert_eq!(balance(&mut server, first), 0, "the wish cost the coin");
    use_well(&mut server, second, well);
    server.step_with(&mut [&mut ada, &mut bo], 4).unwrap();
    assert_eq!(
        balance(&mut server, second),
        0,
        "none to spend: `.not_enough`"
    );
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );

    // 3. Live edits keep the state: two coins, a code edit, a third coin.
    for _ in 0..2 {
        let c = spawn(
            &mut server,
            "patina-coin:coin",
            found[0].1 + glam::Vec3::new(30.0, 0.0, 0.0),
        );
        server.step_with(&mut [&mut ada, &mut bo], 1).unwrap();
        move_to(&mut server, c, first);
        server.step_with(&mut [&mut ada, &mut bo], 6).unwrap();
    }
    assert_eq!(balance(&mut server, first), 2);
    let edited = purse.replace(
        "// new coins enter the economy",
        "// new coins: minted here",
    );
    assert_ne!(edited, purse);
    session
        .save("coin_purse.pta", &edited)
        .expect("the edit compiles");
    let took = wait_for_reload(&mut server, 1);
    eprintln!(
        "the code edit reloaded {} ms after the save",
        took.as_millis()
    );
    assert_eq!(balance(&mut server, first), 2, "the reload kept the purse");
    let c = spawn(
        &mut server,
        "patina-coin:coin",
        found[0].1 + glam::Vec3::new(30.0, 0.0, 0.0),
    );
    server.step_with(&mut [&mut ada, &mut bo], 1).unwrap();
    move_to(&mut server, c, first);
    server.step_with(&mut [&mut ada, &mut bo], 6).unwrap();
    assert_eq!(balance(&mut server, first), 3, "the new code earns");
    // A coin's `value` set live: worth 5 now.
    let rich = spawn(
        &mut server,
        "patina-coin:coin",
        found[0].1 + glam::Vec3::new(30.0, 0.0, 0.0),
    );
    server.step_with(&mut [&mut ada, &mut bo], 2).unwrap();
    set_value(&mut server, rich, 5);
    server.step_with(&mut [&mut ada, &mut bo], 1).unwrap();
    move_to(&mut server, rich, first);
    server.step_with(&mut [&mut ada, &mut bo], 8).unwrap();
    assert_eq!(balance(&mut server, first), 8, "the live setting: 5 more");

    // 4. No script problems all along.
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
    drop(ada);
    drop(bo);
    server.shutdown().unwrap();
}

/// A refused entity op fails the run at the call: without `entity.others` in its
/// `uses`, the coin may not despawn itself, so its touch fails with the reason (a
/// script problem at the line), and the whole run is undone: no coins are kept.
#[test]
fn a_refused_op_fails_the_run_at_the_call() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    let toml = std::fs::read_to_string(dir.join("mod.toml")).unwrap();
    let without = toml.replace("uses = [\"entity.others\"]", "uses = []");
    assert_ne!(without, toml);
    std::fs::write(dir.join("mod.toml"), without).unwrap();
    let content = repo().join("tests/mods/test-patina");
    let mut session = Session::open(&dir, std::slice::from_ref(&content));
    let purse = session.file("coin_purse.pta");
    session.save("coin_purse.pta", &purse).expect("it compiles");
    let players = tmp.path().join("patina-e2e-player");
    player_pack(
        &players,
        "patina-e2e-player",
        &["patina-coin:coin_purse", "patina-coin:coin_purse--owner"],
        false,
    );
    let booted = ModTest::at(&dir)
        .with_dev_mod(&content)
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut found = Vec::new();
    for _ in 0..400 {
        found = bodies(&mut server);
        if !found.is_empty() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = found[0].0;
    server.step_with(&mut [&mut ada], 5).unwrap();
    let coin = spawn(
        &mut server,
        "patina-coin:coin",
        found[0].1 + glam::Vec3::new(30.0, 0.0, 0.0),
    );
    server.step_with(&mut [&mut ada], 2).unwrap();
    move_to(&mut server, coin, body);
    server.step_with(&mut [&mut ada], 6).unwrap();
    let problems = problems(&mut server);
    eprintln!("problems: {problems:?}");
    assert!(
        problems
            .iter()
            .any(|p| p.contains("entity.others") && p.contains("scripts/coin.pta:10")),
        "the refusal is a problem at its line: {problems:?}"
    );
    assert!(alive(&mut server, coin), "nothing was despawned");
    assert_eq!(
        balance(&mut server, body),
        0,
        "the failed run kept no coins"
    );
    drop(ada);
    server.shutdown().unwrap();
}
