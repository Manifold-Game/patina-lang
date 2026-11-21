//! Rung 2 end to end, in a headless Manifold server: the locked door of
//! `examples/scripts/01-door`, as the test mod `tests/mods/patina-door` (its stand-in
//! assets from `tests/mods/test-patina`), in a development session.
//!
//! 1. It compiles and loads; a player carrying the brass key uses the door and the
//!    hinge opens it (its `open` var), turns the door model's `hinge` part and plays
//!    the creak at the door; a second use closes it.
//! 2. A live edit of a setting (the door's key, as the inspector or `/entity set`
//!    writes it) keeps the hinge's state, and the code reads the new value at once:
//!    the player's key no longer fits.
//! 3. A live code edit keeps the state: the hinge stays as it was, and the new code
//!    runs on it.
//! 4. A setting's default edited in the source (`open_angle`) reloads with the state
//!    kept, the door nobody tuned takes the new default, and it still works.
//! 5. (Slice 3) The hinge's `emit opened` reaches the DoorLog's `on hinge.opened`; a
//!    creature carrying the `test:opens_doors` tag opens the door (`other.has_tag`);
//!    the key setting is a real asset reference (an `AssetRef` the script turns back
//!    into its key).

mod support;

use std::sync::Arc;

use manifold_ecs::{Entity, VoxelWorld};
use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, reload, repo};

const MOD_ID: &str = "patina-door";
const HINGE: &str = "patina-door:hinge";
const HINGE_SETTINGS: &str = "patina-door:hinge--settings";
const DOOR_SETTINGS: &str = "patina-door:locked_door--settings";
const DOOR_LOG: &str = "patina-door:door_log--public";
const ITEMS: &str = "manifold:item-kind";

/// The first player's body and where it stands.
fn body(server: &mut Server) -> Option<(u64, glam::Vec3)> {
    server
        .with_world(|world| {
            let found = world
                .hecs_ref()
                .query::<&manifold_server_state::ControlledBy>()
                .iter()
                .map(|(e, _)| Entity(e))
                .next()?;
            let at = world
                .hecs_ref()
                .query_one::<&manifold_ecs::Tracked<manifold_player::components::Position>>(found.0)
                .ok()?
                .get()
                .map(|p| p.0)?;
            Some((found.to_bits(), at))
        })
        .unwrap()
}

fn spawn_door(server: &mut Server, at: glam::Vec3) -> u64 {
    server
        .with_world(move |world: &mut VoxelWorld| {
            let templates = Arc::clone(
                &world.resource::<Arc<manifold_engine::archetype::ArchetypeTemplates>>(),
            );
            let id = templates
                .id("patina-door:door")
                .expect("the door archetype");
            let params = manifold_engine::archetype::SpawnParams {
                position: at,
                ..Default::default()
            };
            manifold_engine::archetype::spawn_archetype(world, id, params)
                .expect("the door spawns")
                .to_bits()
        })
        .unwrap()
}

/// A player's press on the door, as the interaction system decides one.
fn use_door(server: &mut Server, user: u64, door: u64) {
    server
        .with_world(move |world| {
            manifold_server_state::interaction::use_entity(
                world,
                Entity::from_bits(user).unwrap(),
                Entity::from_bits(door).unwrap(),
                0,
                manifold_ai::api::entity::InteractKind::Used,
                None,
                0,
            );
        })
        .unwrap();
    server.step(3).unwrap();
}

fn part_bytes(server: &mut Server, entity: u64, key: &'static str) -> Vec<u8> {
    server
        .with_world(move |world| {
            world
                .get_component::<manifold_engine::DynComponents>(Entity::from_bits(entity).unwrap())
                .expect("the entity's components")
                .get_bytes(patina_manifold::decls::type_id(key))
                .unwrap_or_else(|| panic!("{key}"))
                .to_vec()
        })
        .unwrap()
}

/// The door's moving parts: each one's motion, the value it turns from and to, and
/// over how many ticks (`manifold-anim:part-poses`, what every machine draws).
fn part_poses(server: &mut Server, door: u64) -> Vec<manifold_anim::part_pose::PartChannel> {
    server
        .with_world(move |world| {
            world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<manifold_anim::part_pose::PartPoses>>(
                    Entity::from_bits(door).unwrap().0,
                )
                .map(|p| p.get().channels.clone())
                .unwrap_or_default()
        })
        .unwrap()
}

/// How often `client` has been told `text`, once the server's messages so far have
/// reached it.
fn told(server: &mut Server, client: &mut manifold_mod_test::Client, text: &str) -> usize {
    server.step_with(&mut [client], 3).unwrap();
    client
        .messages()
        .iter()
        .filter(|m| support::is_text(&m.text, text))
        .count()
}

/// The hinge's `open`: its base part is that one bool.
fn open(server: &mut Server, door: u64) -> bool {
    part_bytes(server, door, HINGE) == [1]
}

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

fn string(b: &[u8], at: &mut usize) -> String {
    let n = varint(b, at) as usize;
    let s = String::from_utf8(b[*at..*at + n].to_vec()).unwrap();
    *at += n;
    s
}

/// The hinge's settings: `pivot`, `axis`, `open_angle` (radians), `duration`,
/// `easing`, `sound`.
fn open_angle(server: &mut Server, door: u64) -> f64 {
    let b = part_bytes(server, door, HINGE_SETTINGS);
    let mut at = 0;
    string(&b, &mut at);
    varint(&b, &mut at);
    f64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// An asset's dense id in a registry of the world (its index among the keys).
fn asset_id(server: &mut Server, registry: &'static str, key: &'static str) -> u64 {
    server
        .with_world(move |world| {
            let templates = Arc::clone(
                &world.resource::<Arc<manifold_engine::archetype::ArchetypeTemplates>>(),
            );
            templates
                .data()
                .registry(registry)
                .expect("the registry")
                .keys()
                .iter()
                .position(|k| k == key)
                .unwrap_or_else(|| panic!("{key}")) as u64
        })
        .unwrap()
}

/// The door's `key` setting: an asset reference, the item's dense id.
fn key(server: &mut Server, door: u64) -> u64 {
    varint(&part_bytes(server, door, DOOR_SETTINGS), &mut 0)
}

/// The DoorLog's `openings`.
fn openings(server: &mut Server, door: u64) -> i64 {
    let u = varint(&part_bytes(server, door, DOOR_LOG), &mut 0);
    ((u >> 1) as i64) ^ -((u & 1) as i64)
}

/// Set the door's key, as an editor does (settings declarations: an edit).
fn set_key(server: &mut Server, door: u64, item: &'static str) {
    let item_id = asset_id(server, ITEMS, item) as u32;
    server
        .with_world(move |world| {
            let id = manifold_engine::entity_identity::durable_id(
                world,
                Entity::from_bits(door).unwrap(),
            );
            let batch = manifold_server_state::settings::SettingsBatch {
                editor: manifold_server_state::settings::Editor::Host,
                edits: vec![manifold_server_state::settings::SettingEdit {
                    entity: id,
                    component: DOOR_SETTINGS.into(),
                    field: 0,
                    change: manifold_server_state::settings::SettingChange::Set(
                        manifold_engine::dyn_value::DynScalar::RegistryRef(item_id),
                    ),
                    expect: None,
                }],
            };
            let result = manifold_server_state::settings::apply(world, &batch);
            format!("{result:?}")
        })
        .map(|r| eprintln!("set key {item}: {r}"))
        .unwrap();
    server.step(2).unwrap();
}

/// A stand-in creature carrying the `test:opens_doors` tag, near `at`.
fn spawn_golem(server: &mut Server, at: glam::Vec3) -> u64 {
    server
        .with_world(move |world: &mut VoxelWorld| {
            let templates = Arc::clone(
                &world.resource::<Arc<manifold_engine::archetype::ArchetypeTemplates>>(),
            );
            let id = templates.id("test:golem").expect("the golem archetype");
            let params = manifold_engine::archetype::SpawnParams {
                position: at,
                ..Default::default()
            };
            manifold_engine::archetype::spawn_archetype(world, id, params)
                .expect("the golem spawns")
                .to_bits()
        })
        .unwrap()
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

#[test]
fn the_locked_door_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    let content = repo().join("tests/mods/test-patina");
    let mut session = Session::open(&dir, std::slice::from_ref(&content));
    let hinge = session.file("hinge.pta");
    let locked = session.file("locked_door.pta");
    session
        .save("hinge.pta", &hinge)
        .expect("the door compiles");

    // 1. The key opens it; a second use closes it.
    let players = tmp.path().join("patina-e2e-player");
    player_pack(
        &players,
        "patina-e2e-player",
        &[
            r#""manifold-item:container": (layout: "test:pockets")"#,
            r#""manifold-gameplay:loadout": (slots: [(section: "pockets", index: 0, item: "test:brass_key", count: 1)])"#,
        ],
        false,
    );
    // A creature like test-patina's golem, without its tag.
    support::write(
        &players,
        "data/archetypes/plain.ron",
        r#"Archetype(id: "patina-e2e-player:plain", persistence: Session,
    components: { "manifold-sim:position": (), "manifold-sim:yaw": () })
"#,
    );
    let booted = ModTest::at(&dir)
        .with_dev_mod(&content)
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(ServeOptions::default().development().with_model_catalog())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut found = None;
    for _ in 0..400 {
        found = body(&mut server);
        if found.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let (user, at) = found.unwrap_or_else(|| panic!("ada's body: {:#?}", server.warnings()));
    // Sounds reach a player who is streamed the world around them.
    server
        .step_until(&mut [&mut ada], 2000, |c| c[0].chunk_frames() > 0)
        .expect("ada is streamed the world");
    server.step_with(&mut [&mut ada], 5).unwrap();
    let door = spawn_door(&mut server, at + glam::Vec3::new(1.5, 0.0, 0.0));
    server.step_with(&mut [&mut ada], 2).unwrap();
    assert!(!open(&mut server, door), "a door starts closed");
    assert_eq!(
        key(&mut server, door),
        asset_id(&mut server, ITEMS, "test:brass_key"),
        "the key is an asset reference to the brass key"
    );
    assert!(
        (open_angle(&mut server, door) - std::f64::consts::FRAC_PI_2).abs() < 1e-12,
        "90deg is π/2 radians"
    );
    let creak = server
        .sound_event_id("test:door_creak")
        .unwrap()
        .expect("the creak is a sound event");
    use_door(&mut server, user, door);
    assert!(open(&mut server, door), "the brass key opens it");
    server.step(2).unwrap();
    assert_eq!(openings(&mut server, door), 1, "the DoorLog heard `opened`");
    server.step_with(&mut [&mut ada], 10).unwrap();
    let creaks = |c: &manifold_mod_test::Client| {
        c.sound_events().iter().filter(|s| s.event == creak).count()
    };
    // The hinge turned the door's `hinge` part: one part, about the yaw axis, from
    // shut to 90 degrees, over the hinge's 0.4 s.
    let poses = part_poses(&mut server, door);
    assert_eq!(poses.len(), 1, "one moving part: {poses:?}");
    let turn = poses[0];
    assert_eq!(
        turn.motion,
        manifold_anim::part_pose::PartMotion::Rotate {
            axis: [0.0, 1.0, 0.0]
        },
        "{turn:?}"
    );
    assert_eq!(
        (turn.from, turn.to),
        (0.0, std::f32::consts::FRAC_PI_2),
        "from shut to 90 degrees: {turn:?}"
    );
    assert_eq!(
        u32::from(turn.duration) * 10,
        4 * support::tick_rate(&mut server),
        "over 0.4 s: {turn:?}"
    );
    assert_eq!(
        creaks(&ada),
        1,
        "the hinge creaked at the door: {:#?} {:#?}",
        ada.sound_events(),
        server.warnings()
    );
    use_door(&mut server, user, door);
    assert!(!open(&mut server, door), "a second use closes it");
    // It turns back to shut from where the leaf had got to (the opening turn eases
    // out over 16 ticks; 12 had passed).
    let back = part_poses(&mut server, door)[0];
    assert_eq!(back.to, 0.0, "back to shut: {back:?}");
    assert!(
        back.from > 1.5 && back.from <= std::f32::consts::FRAC_PI_2,
        "from nearly open: {back:?}"
    );
    server.step_with(&mut [&mut ada], 10).unwrap();
    assert_eq!(creaks(&ada), 2);
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );

    // 2. A setting edited live: the code reads the new key at once, and the hinge
    // keeps its state.
    use_door(&mut server, user, door);
    assert!(open(&mut server, door));
    set_key(&mut server, door, "test:iron_key");
    assert_eq!(
        key(&mut server, door),
        asset_id(&mut server, ITEMS, "test:iron_key")
    );
    assert!(open(&mut server, door), "the edit kept the hinge's state");
    assert_eq!(told(&mut server, &mut ada, "It's locked."), 0);
    use_door(&mut server, user, door);
    assert!(
        open(&mut server, door),
        "the brass key no longer fits: it stays open"
    );
    assert_eq!(
        told(&mut server, &mut ada, "It's locked."),
        1,
        "and the player is told so, once"
    );
    set_key(&mut server, door, "test:brass_key");
    use_door(&mut server, user, door);
    assert!(!open(&mut server, door), "the brass key fits again");

    // 3. A code edit, live: the state is kept and the new code runs on it.
    use_door(&mut server, user, door);
    assert!(open(&mut server, door));
    let edited = locked.replace("It's locked.", "Locked. Find the brass key.");
    session
        .save("locked_door.pta", &edited)
        .expect("the edit compiles");
    let took = reload::reloaded(&mut server, MOD_ID);
    eprintln!(
        "the code edit reloaded {} ms after the save",
        took.as_millis()
    );
    assert!(open(&mut server, door), "the reload kept the hinge open");
    // The edit changed what a player without the key is told: with the iron key
    // wanted again, a use says the new words, and the old ones no more.
    set_key(&mut server, door, "test:iron_key");
    use_door(&mut server, user, door);
    assert!(open(&mut server, door), "still no key for it");
    assert_eq!(
        (
            told(&mut server, &mut ada, "Locked. Find the brass key."),
            told(&mut server, &mut ada, "It's locked.")
        ),
        (1, 1),
        "the new code's words, once; the old code's only from before the edit"
    );
    set_key(&mut server, door, "test:brass_key");
    use_door(&mut server, user, door);
    assert!(!open(&mut server, door), "the new code toggles it");

    // 4. A setting's default edited in the source: the door nobody tuned takes it,
    // and the state is kept.
    use_door(&mut server, user, door);
    assert!(open(&mut server, door));
    let wider = hinge.replace("let open_angle = 90deg", "let open_angle = 110deg");
    session
        .save("hinge.pta", &wider)
        .expect("the edit compiles");
    let took = reload::reloaded(&mut server, MOD_ID);
    eprintln!(
        "the default edit reloaded {} ms after the save",
        took.as_millis()
    );
    server.step(3).unwrap();
    assert!(open(&mut server, door), "the reload kept the hinge open");
    // Nobody tuned this door's angle: it takes the new default (settings declarations
    // §4, as built in slice 3).
    let angle = open_angle(&mut server, door);
    eprintln!(
        "open_angle after the default edit: {} deg",
        angle.to_degrees()
    );
    assert!(
        (angle.to_degrees() - 110.0).abs() < 1e-9,
        "the new default reached the door: {} deg",
        angle.to_degrees()
    );
    use_door(&mut server, user, door);
    assert!(!open(&mut server, door), "it still works");

    // 5. A creature carrying the tag opens it: `on use(other)` and `has_tag`. One
    // without the tag does not (so `has_tag` is not simply true).
    let before = openings(&mut server, door);
    let plain = support::spawn(
        &mut server,
        "patina-e2e-player:plain",
        at + glam::Vec3::new(2.5, 0.0, 1.0),
    );
    server.step(2).unwrap();
    use_door(&mut server, plain, door);
    assert!(
        !open(&mut server, door),
        "a creature without the tag does not open it"
    );
    server.step(2).unwrap();
    assert_eq!(openings(&mut server, door), before);
    let golem = spawn_golem(&mut server, at + glam::Vec3::new(2.5, 0.0, 0.0));
    server.step(2).unwrap();
    use_door(&mut server, golem, door);
    assert!(open(&mut server, door), "the tagged golem opened it");
    server.step(2).unwrap();
    assert_eq!(openings(&mut server, door), before + 1);
    use_door(&mut server, golem, door);
    assert!(!open(&mut server, door), "and closed it");
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
    drop(ada);
    server.shutdown().unwrap();
}
