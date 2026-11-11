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

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use manifold_ecs::{Entity, VoxelWorld};
use manifold_mod_test::{ModTest, ServeOptions, Server};
use patina_db::Db;
use patina_host::HostBundle;
use patina_manifold::Backend;
use patina_manifold::package::{ShapeLedger, write_atomic};
use patina_syntax::LineIndex;

const MOD_ID: &str = "patina-door";
const HINGE: &str = "patina-door:hinge";
const HINGE_SETTINGS: &str = "patina-door:hinge--settings";
const DOOR_SETTINGS: &str = "patina-door:locked_door--settings";
const DOOR_LOG: &str = "patina-door:door_log--public";
const ITEMS: &str = "manifold:item-kind";

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        let name = e.file_name();
        let s = name.to_string_lossy();
        if s.ends_with(".component.wasm") || s == "contract.toml" || s == ".patina" {
            continue;
        }
        if p.is_dir() {
            copy_dir(&p, &to.join(&name));
        } else {
            std::fs::copy(&p, to.join(&name)).unwrap();
        }
    }
}

/// A data pack whose only job is a body for the test's player, with pockets holding
/// the brass key (test-patina's).
fn player_pack(dir: &Path) {
    let write = |rel: &str, text: &str| {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(
        "mod.toml",
        "[package]
id = \"patina-e2e-player\"
name = \"patina-e2e-player\"
display_name = \"Patina e2e player\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"data-pack\"
data_format = 1
",
    );
    write(
        "data/player/designate.ron",
        "(archetype: \"patina-e2e-player:body\")
",
    );
    write(
        "data/archetypes/body.ron",
        r#"Archetype(id: "patina-e2e-player:body", persistence: External,
    components: {
        "manifold-sim:position": (), "manifold-sim:velocity": (), "manifold-sim:yaw": (),
        "manifold-sim:pitch": (), "manifold-sim:motion-mode": (), "manifold-sim:display-name": (),
        "manifold-sim:camera": (eye_offset: (x: 0.0, y: 1.6, z: 0.0), fov_radians: 1.5707964),
        "manifold-sim:body-ref": (body: "patina-e2e-player:frame"),
        "manifold-item:container": (layout: "test:pockets"),
        "manifold-gameplay:loadout": (
            slots: [(section: "pockets", index: 0, item: "test:brass_key", count: 1)],
        ),
    })
"#,
    );
    write(
        "data/player_bodies/frame.ron",
        r#"PlayerBody(id: "patina-e2e-player:frame", half_width: 0.3, height: 1.8, step_height: 0.5,
    jump_velocity: 6.0, terminal_velocity: 30.0, gravity_scale: 1.0, reference_speed: 4.0,
    sprint_mul: 1.0, sneak_mul: 1.0, fly_speed: 8.0, fly_vertical_speed: 6.0, fly_sprint_mul: 1.0,
    climb_speed: 0.0, max_drop: 3.0, debug_speed_mul: 1.0, carry_decay_ground: 12.0,
    carry_decay_air: 0.5, carry_max: 40.0, mass_kg: 75.0, impact: (landing: 10.0, wall: 10.0, struck: 4.0),
    footstep: (stride: 1.8, land_min_drop: 0.5), sneak_eye_factor: 1.0, sneak_eye_lerp_ms: 150,
    held_light_height: 1.2,
    controls: (jump: None, sneak: None, sprint: None, toggle_flight: None, debug_speed: None))
"#,
    );
}

/// The mod folder and a compiler session over it, as `patina watch` holds one.
struct Session {
    dir: PathBuf,
    db: Db,
    ledger: ShapeLedger,
}

impl Session {
    fn new(dir: PathBuf, with: &[PathBuf]) -> Self {
        let bundle =
            HostBundle::read_manifold_checkout(&repo().join("engine")).expect("the host bundle");
        let backend = Arc::new(Backend::new(bundle).expect("the backend"));
        let mut db = Db::new(backend);
        // The assets the scripts name: the mod's and the test content's.
        let mut assets = patina_sema::Assets::default();
        for d in std::iter::once(&dir).chain(with) {
            let mut stack = vec![d.join("data")];
            while let Some(p) = stack.pop() {
                for e in std::fs::read_dir(&p).into_iter().flatten().flatten() {
                    let path = e.path();
                    if path.is_dir() {
                        stack.push(path);
                    } else {
                        let rel = path
                            .strip_prefix(d)
                            .unwrap()
                            .to_string_lossy()
                            .replace('\\', "/");
                        let text = std::fs::read_to_string(&path).unwrap();
                        patina_manifold::assets::add_data_file(&mut assets, &rel, &text);
                    }
                }
            }
            if let Ok(text) = std::fs::read_to_string(d.join("assets.txt")) {
                patina_manifold::assets::add_listed(&mut assets, &text);
            }
        }
        db.set_assets(assets);
        db.set_uses(patina_manifold::package::uses_of_mod_toml(
            &std::fs::read_to_string(dir.join("mod.toml")).unwrap(),
        ));
        Session {
            dir,
            db,
            ledger: ShapeLedger::default(),
        }
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join("scripts").join(name)).unwrap()
    }

    /// Save `src` as `scripts/<name>` and compile the mod: the package is written only
    /// when it compiles.
    fn save(&mut self, name: &str, src: &str) -> Result<(), Vec<String>> {
        std::fs::write(self.dir.join("scripts").join(name), src).unwrap();
        for f in ["hinge.pta", "locked_door.pta", "door_log.pta"] {
            let text = std::fs::read_to_string(self.dir.join("scripts").join(f)).unwrap();
            self.db.set_file(&format!("scripts/{f}"), text);
        }
        let build = self.db.build(MOD_ID, &self.ledger);
        let Some(linked) = build.linked else {
            return Err(build
                .diagnostics
                .iter()
                .filter(|d| d.is_error())
                .map(|d| {
                    let text = self.db.file(&d.file).unwrap_or_default();
                    let at = LineIndex::new(text).line_col(d.range.start);
                    format!("{}:{}:{} {} {}", d.file, at.line, at.col, d.code, d.message)
                })
                .collect());
        };
        self.ledger = build.ledger;
        write_atomic(
            &self.dir.join("contract.toml"),
            linked.contract_toml.as_bytes(),
        )
        .unwrap();
        write_atomic(
            &self.dir.join("patina_door.component.wasm"),
            &linked.component,
        )
        .unwrap();
        Ok(())
    }
}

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

/// The door's part poses, as their debug text (empty when it has none).
fn part_poses(server: &mut Server, door: u64) -> String {
    server
        .with_world(move |world| {
            world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<manifold_anim::part_pose::PartPoses>>(
                    Entity::from_bits(door).unwrap().0,
                )
                .map(|p| format!("{:?}", p.get()))
                .unwrap_or_default()
        })
        .unwrap()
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

fn reloads(server: &Server) -> usize {
    server
        .log()
        .iter()
        .filter(|r| {
            r.message.contains("reloaded `patina-door`") && r.message.starts_with("code watch")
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

#[test]
fn the_locked_door_end_to_end() {
    if !repo().join("engine/crates/manifold-mod-test").exists() {
        eprintln!("no engine linked at engine/; skipped");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_dir(&repo().join("tests/mods/patina-door"), &dir);
    let content = repo().join("tests/mods/test-patina");
    let mut session = Session::new(dir.clone(), std::slice::from_ref(&content));
    let hinge = session.file("hinge.pta");
    let locked = session.file("locked_door.pta");
    session
        .save("hinge.pta", &hinge)
        .expect("the door compiles");

    // 1. The key opens it; a second use closes it.
    let players = tmp.path().join("patina-e2e-player");
    player_pack(&players);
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
    // The hinge turned the door's `hinge` part: a part pose on every machine.
    assert!(
        part_poses(&mut server, door).contains("Rotate"),
        "the hinge part turns: {}",
        part_poses(&mut server, door)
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
    use_door(&mut server, user, door);
    assert!(
        open(&mut server, door),
        "the brass key no longer fits: it stays open"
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
    let took = wait_for_reload(&mut server, 1);
    eprintln!(
        "the code edit reloaded {} ms after the save",
        took.as_millis()
    );
    assert!(open(&mut server, door), "the reload kept the hinge open");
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
    let took = wait_for_reload(&mut server, 2);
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

    // 5. A creature carrying the tag opens it: `on use(other)` and `has_tag`.
    let before = openings(&mut server, door);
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
