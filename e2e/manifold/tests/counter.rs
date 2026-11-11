//! The first slice end to end, in a headless Manifold server (the engine's mod test
//! harness, `manifold-mod-test`, as an outside mod's tests use it).
//!
//! One server runs the whole story, as a creator's session would:
//!
//! 1. the click counter compiles, loads as a dev mod, and each use of a post counts
//!    up in its synced part;
//! 2. editing `10` to `5` and saving reloads the code live: the count is kept and
//!    the new code counts on;
//! 3. a save with a type error writes nothing: the error names its line, and the
//!    running code keeps counting;
//! 4. a fault (`%` by zero) fails the run, which is undone, and is a script problem
//!    whose frames carry the source line, from the module's `manifold.debug`;
//! 5. uses reach the mod through a declared handler (no subscription): when one of
//!    two uses taken in the same call fails, the other is delivered again and counts;
//!    an int that overflows fails its run the same way;
//! 6. after a save and a restart, the counts are kept and a use still counts: the
//!    handler is declared, so nothing has to be subscribed again.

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

const MOD_ID: &str = "patina-counter";
const PUBLIC_PART: &str = "patina-counter:counter--public";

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

/// A data pack whose only job is a body for the test's player: the counter mod
/// designates none, as a mod on a game would not.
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
    fn new(dir: PathBuf) -> Self {
        let bundle =
            HostBundle::read_manifold_checkout(&repo().join("engine")).expect("the host bundle");
        let backend = Arc::new(Backend::new(bundle).expect("the backend"));
        let mut db = Db::new(backend);
        let hud = "assets/ui/hud/counter.ui.ron";
        db.set_screen(hud, std::fs::read_to_string(dir.join(hud)).unwrap());
        Session {
            dir,
            db,
            ledger: ShapeLedger::default(),
        }
    }

    /// Save `src` and compile it: the package is written only when it compiles.
    fn save(&mut self, src: &str) -> Result<(), Vec<String>> {
        std::fs::write(self.dir.join("scripts/counter.pta"), src).unwrap();
        self.db.set_file("scripts/counter.pta", src.to_string());
        let build = self.db.build(MOD_ID, &self.ledger);
        let Some(linked) = build.linked else {
            let ix = LineIndex::new(src);
            return Err(build
                .diagnostics
                .iter()
                .map(|d| {
                    let at = ix.line_col(d.range.start);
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
            &self.dir.join("patina_counter.component.wasm"),
            &linked.component,
        )
        .unwrap();
        Ok(())
    }
}

fn line_of(src: &str, needle: &str) -> u32 {
    src.lines().position(|l| l.contains(needle)).expect(needle) as u32 + 1
}

/// The first player's body.
fn body(server: &mut Server) -> Option<u64> {
    server
        .with_world(|world| {
            let found = world
                .hecs_ref()
                .query::<&manifold_server_state::ControlledBy>()
                .iter()
                .map(|(e, _)| Entity(e).to_bits())
                .next();
            found
        })
        .unwrap()
}

fn spawn_post(server: &mut Server) -> u64 {
    server
        .with_world(|world: &mut VoxelWorld| {
            let templates = Arc::clone(
                &world.resource::<Arc<manifold_engine::archetype::ArchetypeTemplates>>(),
            );
            let id = templates
                .id("patina-counter:post")
                .expect("the post archetype");
            manifold_engine::archetype::spawn_archetype(world, id, Default::default())
                .expect("the post spawns")
                .to_bits()
        })
        .unwrap()
}

/// A player's press on the post, as the interaction system decides one.
fn use_post(server: &mut Server, user: u64, post: u64) {
    press(server, user, post);
    server.step(2).unwrap();
}

/// A press, not yet stepped: presses made before one step reach the mod in one call.
fn press(server: &mut Server, user: u64, post: u64) {
    server
        .with_world(move |world| {
            manifold_server_state::interaction::use_entity(
                world,
                Entity::from_bits(user).unwrap(),
                Entity::from_bits(post).unwrap(),
                0,
                manifold_ai::api::entity::InteractKind::Used,
                None,
                0,
            );
        })
        .unwrap();
}

/// Every post's handle, by its synced part.
fn posts(server: &mut Server) -> Vec<u64> {
    server
        .with_world(|world| {
            let id = manifold_mod_types_type_id(PUBLIC_PART);
            let mut found: Vec<u64> = world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
                .filter(|(_, bag)| bag.get_bytes(id).is_some())
                .map(|(e, _)| Entity(e).to_bits())
                .collect();
            found.sort();
            found
        })
        .unwrap()
}

fn problems(
    server: &mut Server,
) -> Vec<manifold_net_protocol::protocol::script_feed::ScriptProblem> {
    server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptFeedLog>()
                .problems()
                .cloned()
                .collect()
        })
        .unwrap()
}

/// Boot the mod in `dir` beside the player pack, as a development session over the
/// saves folder `saves`, and wait for a player's body.
fn serve(dir: &Path, players: &Path, saves: &Path) -> (Server, manifold_mod_test::Client, u64) {
    let booted = ModTest::at(dir)
        .with_dev_mod(players)
        .boot()
        .expect("the mod boots");
    assert!(booted.mod_ids().contains(&MOD_ID.to_string()));
    let mut server = booted
        .serve_with(ServeOptions::default().development().saves_in(saves))
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut user = None;
    for _ in 0..400 {
        user = body(&mut server);
        if user.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let user = user.expect("ada's body");
    server.step(5).unwrap();
    (server, ada, user)
}

/// The post's `clicks`, from its synced part's bytes (one zigzag varint).
fn clicks(server: &mut Server, post: u64) -> i64 {
    server
        .with_world(move |world| {
            let bag = world
                .get_component::<manifold_engine::DynComponents>(Entity::from_bits(post).unwrap())
                .expect("the post's components");
            let bytes = bag
                .get_bytes(manifold_mod_types_type_id(PUBLIC_PART))
                .expect("the synced part")
                .to_vec();
            let (mut v, mut shift) = (0u64, 0);
            for b in bytes {
                v |= u64::from(b & 0x7f) << shift;
                shift += 7;
                if b & 0x80 == 0 {
                    break;
                }
            }
            ((v >> 1) as i64) ^ -((v & 1) as i64)
        })
        .unwrap()
}

fn manifold_mod_types_type_id(key: &str) -> u64 {
    patina_manifold::decls::type_id(key)
}

/// The synced part's persist version: the reload keeps saving it.
fn persist_version(server: &mut Server) -> Option<u32> {
    server
        .with_world(|world| {
            world
                .resource::<manifold_engine::ComponentMetaRegistry>()
                .get_str(PUBLIC_PART)
                .and_then(|row| row.persist.version())
                .map(u32::from)
        })
        .unwrap()
}

fn reloads(server: &Server) -> usize {
    server
        .log()
        .iter()
        .filter(|r| {
            r.message.contains("reloaded `patina-counter`") && r.message.starts_with("code watch")
        })
        .count()
}

/// Step until the code watch has reloaded the mod `n` times in all.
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

#[test]
fn the_click_counter_end_to_end() {
    if !repo().join("engine/crates/manifold-mod-test").exists() {
        eprintln!("no engine linked at engine/; skipped");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("patina-counter");
    copy_dir(&repo().join("tests/mods/patina-counter"), &dir);
    let original = std::fs::read_to_string(dir.join("scripts/counter.pta")).unwrap();
    let mut session = Session::new(dir.clone());
    session.save(&original).expect("the counter compiles");

    // 1. It loads, and each use counts. A small data pack gives players a body.
    let players = tmp.path().join("patina-e2e-player");
    player_pack(&players);
    let saves = tmp.path().join("saves");
    let (mut server, ada, user) = serve(&dir, &players, &saves);
    let post = spawn_post(&mut server);
    server.step(2).unwrap();
    assert_eq!(
        persist_version(&mut server),
        Some(1),
        "the counter is saved"
    );
    assert_eq!(clicks(&mut server, post), 0);
    for n in 1..=12 {
        use_post(&mut server, user, post);
        assert_eq!(clicks(&mut server, post), n, "use {n}");
    }

    // 2. Ten to five: the new code runs on the kept count.
    let five = original.replace("clicks % 10 == 0", "clicks % 5 == 0");
    session.save(&five).expect("the edit compiles");
    let took = wait_for_reload(&mut server, 1);
    eprintln!("the edit reloaded {} ms after the save", took.as_millis());
    assert_eq!(
        clicks(&mut server, post),
        12,
        "the count survives the reload"
    );
    assert_eq!(
        persist_version(&mut server),
        Some(1),
        "the counter is still saved"
    );
    use_post(&mut server, user, post);
    assert_eq!(clicks(&mut server, post), 13);

    // 3. A type error: the error names its line; nothing is written, so the running
    // code keeps counting.
    let wrong = five.replace("clicks += 1", "clicks += \"a\"");
    let errors = session.save(&wrong).expect_err("a type error");
    let line = line_of(&wrong, "clicks += \"a\"");
    assert!(
        errors[0].starts_with(&format!("scripts/counter.pta:{line}:"))
            && errors[0].contains("P0306"),
        "{errors:?}"
    );
    for _ in 0..40 {
        server.step(1).unwrap();
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(reloads(&server), 1, "nothing reloaded");
    use_post(&mut server, user, post);
    assert_eq!(
        clicks(&mut server, post),
        14,
        "the last code that compiled runs"
    );

    // 4. A fault: `%` by zero fails the run, which is undone, and the problem has its
    // line from the debug section.
    let faulty = five.replace(
        "let lap = clicks % 5 == 0",
        "let none = clicks - clicks\n        let lap = clicks % none == 0",
    );
    session.save(&faulty).expect("the fault compiles");
    wait_for_reload(&mut server, 2);
    use_post(&mut server, user, post);
    server.step(2).unwrap();
    assert_eq!(clicks(&mut server, post), 14, "the failed run is undone");
    let found = problems(&mut server);
    let problem = found.last().expect("a script problem");
    eprintln!("{}", problem.notice());
    let fault_line = line_of(&faulty, "clicks % none");
    assert_eq!(problem.module, MOD_ID);
    assert!(problem.reason.contains("by zero"), "{}", problem.reason);
    let at = problem.primary_position().expect("a source position");
    assert_eq!(
        (at.path.as_str(), at.line),
        ("scripts/counter.pta", fault_line)
    );
    // The fault's site, then the trapping frame resolved through the line table.
    let frame = problem
        .frames
        .iter()
        .skip(1)
        .find(|f| f.function == "Counter.use")
        .expect("the handler's frame");
    assert_eq!(
        frame.at.as_ref().map(|p| p.line),
        Some(fault_line),
        "{:#?}",
        problem.frames
    );
    assert_eq!(problem.label.as_deref(), Some("Counter.use"));

    // The original code back: it counts again from the kept value.
    session.save(&original).expect("the original compiles");
    wait_for_reload(&mut server, 3);
    use_post(&mut server, user, post);
    assert_eq!(clicks(&mut server, post), 15);

    // 5. Redelivery. This code fails a use that takes a post to 3. Two posts, at 2
    // and 0, are used before one step, so both uses reach one call of the handler
    // system: the first fails and is dropped (a strike); the second, taken by the
    // same call, is delivered again and counts.
    let third_fails = original.replace(
        "let lap = clicks % 10 == 0",
        "let left = 3 - clicks\n        let lap = 6 % left == 0",
    );
    session
        .save(&third_fails)
        .expect("the failing code compiles");
    wait_for_reload(&mut server, 4);
    let (a, b) = (spawn_post(&mut server), spawn_post(&mut server));
    server.step(2).unwrap();
    use_post(&mut server, user, a);
    use_post(&mut server, user, a);
    assert_eq!(clicks(&mut server, a), 2);
    let before = problems(&mut server).len();
    press(&mut server, user, a);
    press(&mut server, user, b);
    server.step(2).unwrap();
    let after = problems(&mut server);
    assert_eq!(after.len(), before + 1, "one failed use: {after:#?}");
    let failed = after.last().unwrap();
    assert!(failed.reason.contains("by zero"), "{}", failed.reason);
    assert_eq!(clicks(&mut server, a), 2, "the failed use is undone");
    assert_eq!(
        clicks(&mut server, b),
        1,
        "the use taken with it is delivered again"
    );

    // An int that overflows fails the run as a fault does: undone, a problem with
    // its line (decisions, "Types and values").
    let overflows = original.replace("clicks += 1", "clicks += 9223372036854775807");
    session.save(&overflows).expect("the overflow compiles");
    wait_for_reload(&mut server, 5);
    use_post(&mut server, user, b);
    let found = problems(&mut server);
    let overflow = found.last().unwrap();
    assert!(
        overflow.reason.contains("`+` overflowed"),
        "{}",
        overflow.reason
    );
    assert_eq!(
        overflow.primary_position().map(|p| p.line),
        Some(line_of(&overflows, "clicks += 9223372036854775807"))
    );
    assert_eq!(clicks(&mut server, b), 1, "the overflowing run is undone");

    // 6. Save and restart: the counts are kept, and the declared handler hears uses
    // again with nothing to subscribe.
    session.save(&original).expect("the original compiles");
    wait_for_reload(&mut server, 6);
    let all = posts(&mut server);
    let mut counts: Vec<i64> = all.iter().map(|p| clicks(&mut server, *p)).collect();
    assert_eq!(counts.len(), 3, "three posts");
    drop(ada);
    server.shutdown().unwrap();
    let (mut server, _ada, user) = serve(&dir, &players, &saves);
    let all = posts(&mut server);
    let mut kept: Vec<i64> = all.iter().map(|p| clicks(&mut server, *p)).collect();
    counts.sort();
    kept.sort();
    assert_eq!(kept, counts, "the counts are loaded from the save");
    let first = all[0];
    let was = clicks(&mut server, first);
    use_post(&mut server, user, first);
    assert_eq!(
        clicks(&mut server, first),
        was + 1,
        "a use counts after the restart"
    );
    server.shutdown().unwrap();
}
