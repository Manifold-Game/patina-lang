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

use std::path::{Path, PathBuf};
use std::sync::Arc;

use manifold_ecs::{Entity, VoxelWorld};
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use patina_db::Db;
use patina_host::HostBundle;
use patina_manifold::Backend;
use patina_manifold::package::{ShapeLedger, write_atomic};

const MOD_ID: &str = "patina-frost";
const SCRIPTS: [&str; 3] = ["frost_staff.pta", "cooldown.pta", "effects.pta"];
const EFFECTS_PUBLIC: &str = "patina-frost:effects--public";
const COOLDOWN: &str = "patina-frost:cooldown";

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

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// The test's players (a body carrying Effects) and the staff: an entity carrying
/// the staff and its Cooldown, which a player uses.
fn pack(dir: &Path) {
    write(
        dir,
        "mod.toml",
        "[package]
id = \"patina-e2e-staff\"
name = \"patina-e2e-staff\"
display_name = \"Patina e2e staff\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"data-pack\"
data_format = 1

[assets]
dir = \"assets\"
",
    );
    write(
        dir,
        "data/player/designate.ron",
        "(archetype: \"patina-e2e-staff:body\")\n",
    );
    write(
        dir,
        "data/archetypes/body.ron",
        r#"Archetype(id: "patina-e2e-staff:body", persistence: External,
    components: {
        "manifold-sim:position": (), "manifold-sim:velocity": (), "manifold-sim:yaw": (),
        "manifold-sim:pitch": (), "manifold-sim:motion-mode": (), "manifold-sim:display-name": (),
        "manifold-sim:camera": (eye_offset: (x: 0.0, y: 1.6, z: 0.0), fov_radians: 1.5707964),
        "manifold-sim:body-ref": (body: "patina-e2e-staff:frame"),
        "patina-frost:effects": (),
        "patina-frost:effects--public": (),
    })
"#,
    );
    write(
        dir,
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
    write(
        dir,
        "data/player_bodies/frame.ron",
        r#"PlayerBody(id: "patina-e2e-staff:frame", half_width: 0.3, height: 1.8, step_height: 0.5,
    jump_velocity: 6.0, terminal_velocity: 30.0, gravity_scale: 1.0, reference_speed: 4.0,
    sprint_mul: 1.0, sneak_mul: 1.0, fly_speed: 8.0, fly_vertical_speed: 6.0, fly_sprint_mul: 1.0,
    climb_speed: 0.0, max_drop: 3.0, debug_speed_mul: 1.0, carry_decay_ground: 12.0,
    carry_decay_air: 0.5, carry_max: 40.0, mass_kg: 75.0, impact: (landing: 10.0, wall: 10.0, struck: 4.0),
    footstep: (stride: 1.8, land_min_drop: 0.5), sneak_eye_factor: 1.0, sneak_eye_lerp_ms: 150,
    held_light_height: 1.2,
    controls: (jump: None, sneak: None, sprint: None, toggle_flight: None, debug_speed: None))
"#,
    );
    write(
        dir,
        "assets/blocks/floor.ron",
        r#"Block(name: "patina-e2e-staff:floor", is_solid: true, render_pass: Opaque,
    textures: All("patina-e2e-staff:block/floor"))
"#,
    );
    write(
        dir,
        "data/declarations/blocks.ron",
        "[\"blocks/floor.ron\"]\n",
    );
}

fn data_files(root: &Path) -> Vec<(String, String)> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else if p.extension().is_some_and(|x| x == "ron") {
                let rel = p
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, std::fs::read_to_string(&p).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(&root.join("data"), root, &mut out);
    out
}

/// Compile the mod in `dir` with the example's baseline staff as its staff.
fn build(dir: &Path, players: &Path) {
    let bundle =
        HostBundle::read_manifold_checkout(&repo().join("engine")).expect("the host bundle");
    let backend = Arc::new(Backend::new(bundle).expect("the backend"));
    let mut db = Db::new(backend);
    let mut assets = patina_sema::Assets::default();
    for root in [
        dir.to_path_buf(),
        repo().join("tests/mods/base-standins"),
        players.to_path_buf(),
    ] {
        for (rel, text) in data_files(&root) {
            patina_manifold::assets::add_data_file(&mut assets, &rel, &text);
        }
    }
    patina_manifold::assets::finish(&mut assets);
    db.set_assets(assets);
    for f in SCRIPTS {
        let text = std::fs::read_to_string(dir.join("scripts").join(f)).unwrap();
        db.set_file(&format!("scripts/{f}"), text);
    }
    let b = db.build(MOD_ID, &ShapeLedger::default());
    let Some(linked) = b.linked else {
        panic!("the baseline staff compiles: {:?}", b.diagnostics);
    };
    write_atomic(&dir.join("contract.toml"), linked.contract_toml.as_bytes()).unwrap();
    write_atomic(&dir.join("patina_frost.component.wasm"), &linked.component).unwrap();
}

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

/// Whether the caster's body holds the staff's recharge (the engine's reaction
/// cooldown, keyed in the mod's names).
fn recharging(server: &mut Server, caster: u64) -> bool {
    server
        .with_world(move |world| {
            let e = Entity::from_bits(caster).unwrap().0;
            let key = manifold_gameplay::reaction::CooldownKey::of(COOLDOWN).0;
            world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<manifold_gameplay::reaction::ReactionCooldowns>>(e)
                .is_ok_and(|c| c.get().entries.iter().any(|(k, _, _)| *k == key))
        })
        .unwrap()
}

/// `n` ticks, the caster sending its input each one (as a game client does: a
/// player's reaction cooldowns count its input ticks).
fn steps(server: &mut Server, caster: &mut Client, target: &mut Client, n: u32) {
    for _ in 0..n {
        caster.send_input(manifold_net_protocol::protocol::input::InputFrame::default());
        server.step_with(&mut [caster, target], 1).unwrap();
    }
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

#[test]
fn the_baseline_staff_end_to_end() {
    if !repo().join("engine/crates/manifold-mod-test").exists() {
        eprintln!("no engine linked at engine/; skipped");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_dir(&repo().join("tests/mods/patina-frost"), &dir);
    std::fs::write(
        dir.join("scripts/frost_staff.pta"),
        std::fs::read_to_string(repo().join("examples/scripts/12-frost-staff/frost_staff.pta"))
            .unwrap(),
    )
    .unwrap();
    let players = tmp.path().join("patina-e2e-staff");
    pack(&players);
    build(&dir, &players);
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
    steps(&mut server, &mut caster, &mut target, 10);
    assert!(!recharging(&mut server, me));

    // The cast: the target slowed, the caster hastened, the recharge started.
    use_staff(&mut server, &mut [&mut caster, &mut target], me, staff);
    assert_eq!(applied(&mut server, them), 1, "the target was slowed");
    assert_eq!(applied(&mut server, me), 1, "the caster was hastened");
    assert!(
        recharging(&mut server, me),
        "the recharge runs on the caster's body"
    );
    assert!(!caster.sound_events().is_empty(), "the cast sound played");

    // At once again: refused, and nothing applied.
    use_staff(&mut server, &mut [&mut caster, &mut target], me, staff);
    assert_eq!(applied(&mut server, them), 1);
    assert!(
        told(&caster).contains(&"The staff is still recharging.".to_string()),
        "{:?}",
        told(&caster)
    );

    // A second and more later (the recharge is a second): it casts again.
    steps(&mut server, &mut caster, &mut target, 50);
    use_staff(&mut server, &mut [&mut caster, &mut target], me, staff);
    assert_eq!(
        applied(&mut server, them),
        2,
        "cast again after the recharge"
    );
    assert_eq!(applied(&mut server, me), 2);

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
        told(&caster).contains(&"Nothing in range.".to_string()),
        "{:?}",
        told(&caster)
    );
    assert_eq!(applied(&mut server, them), 2);
    server.shutdown().unwrap();
}
