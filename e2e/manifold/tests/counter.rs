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

mod support;

use std::path::Path;
use std::sync::Arc;

use manifold_ecs::{Entity, VoxelWorld};
use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, reload};

const MOD_ID: &str = "patina-counter";
const PUBLIC_PART: &str = "patina-counter:counter--public";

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

/// How often `ada` has been told "Ten more!", after the server's messages so far
/// reached her client.
fn laps_told(server: &mut Server, ada: &mut manifold_mod_test::Client) -> usize {
    server.step_with(&mut [ada], 3).unwrap();
    ada.messages()
        .iter()
        .filter(|m| m.text == "Ten more!")
        .count()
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

#[test]
fn the_click_counter_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("patina-counter");
    copy_sources(MOD_ID, &dir);
    let mut session = Session::open(&dir, &[]);
    let original = session.file("counter.pta");
    session.build().expect("the counter compiles");
    // The component carries the shape a later session compares a save with
    // (`patina:reload-shape`, a custom section): the engine loads such a component
    // from here on, in every test of this suite. If a host comes to refuse a section
    // it does not know, the boot below is where it shows.
    let component = std::fs::read(session.component()).unwrap();
    let shape = patina_db::ReloadShape::from_component(&component)
        .expect("the component carries its reload shape");
    assert!(
        shape
            .to_text()
            .contains("component counter Counter scripts/counter.pta"),
        "{}",
        shape.to_text()
    );
    // A save that changes nothing writes nothing: the engine's watch sees no change.
    let again = session
        .save("counter.pta", &original)
        .expect("the same source compiles");
    assert!(!again.wrote, "an unchanged save leaves the component alone");

    // 1. It loads, and each use counts. A small data pack gives players a body.
    let players = tmp.path().join("patina-e2e-player");
    player_pack(&players, "patina-e2e-player", &[], false);
    let saves = tmp.path().join("saves");
    let (mut server, mut ada, user) = serve(&dir, &players, &saves);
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
        assert_eq!(
            laps_told(&mut server, &mut ada),
            usize::from(n >= 10),
            "use {n}: told at the tenth use, and only then"
        );
    }

    // 2. Ten to five: the new code runs on the kept count.
    let five = original.replace("clicks % 10 == 0", "clicks % 5 == 0");
    session
        .save("counter.pta", &five)
        .expect("the edit compiles");
    let took = reload::reloaded(&mut server, MOD_ID);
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
    // Under the old code nothing is said between 10 and 20; the new code says it
    // at 15. So the message at 15 is the new code running.
    for n in 13..=15 {
        use_post(&mut server, user, post);
        assert_eq!(clicks(&mut server, post), n);
        assert_eq!(
            laps_told(&mut server, &mut ada),
            1 + usize::from(n == 15),
            "use {n}: the new code says it at 15"
        );
    }

    // 3. A type error: the error names its line; nothing is written, so the running
    // code keeps counting.
    let wrong = five.replace("clicks += 1", "clicks += \"a\"");
    let errors = session
        .save("counter.pta", &wrong)
        .expect_err("a type error");
    let line = line_of(&wrong, "clicks += \"a\"");
    assert_eq!(
        errors,
        [format!(
            "scripts/counter.pta:{line}:19 P0306 `clicks` is an int, so `+=` needs an int, but this is a string"
        )]
    );
    // (`Session::build` checks that a build with errors left the component file as
    // it was.)
    // (That it reloaded nothing shows at the next save, below: its reload is this
    // server's second, not its third.)
    use_post(&mut server, user, post);
    assert_eq!(
        clicks(&mut server, post),
        16,
        "the last code that compiled runs"
    );

    // 4. A fault: `%` by zero fails the run, which is undone, and the problem has its
    // line from the debug section.
    let faulty = five.replace(
        "let lap = clicks % 5 == 0",
        "let none = clicks - clicks\n        let lap = clicks % none == 0",
    );
    session
        .save("counter.pta", &faulty)
        .expect("the fault compiles");
    reload::reloaded(&mut server, MOD_ID);
    use_post(&mut server, user, post);
    server.step(2).unwrap();
    assert_eq!(clicks(&mut server, post), 16, "the failed run is undone");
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
    session
        .save("counter.pta", &original)
        .expect("the original compiles");
    reload::reloaded(&mut server, MOD_ID);
    use_post(&mut server, user, post);
    assert_eq!(clicks(&mut server, post), 17);
    assert_eq!(
        laps_told(&mut server, &mut ada),
        2,
        "nothing more was said since 15"
    );

    // 5. Redelivery. This code fails a use that takes a post to 3. Two posts, at 2
    // and 0, are used before one step, so both uses reach one call of the handler
    // system: the first fails and is dropped (a strike); the second, taken by the
    // same call, is delivered again and counts.
    let third_fails = original.replace(
        "let lap = clicks % 10 == 0",
        "let left = 3 - clicks\n        let lap = 6 % left == 0",
    );
    session
        .save("counter.pta", &third_fails)
        .expect("the failing code compiles");
    reload::reloaded(&mut server, MOD_ID);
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
    session
        .save("counter.pta", &overflows)
        .expect("the overflow compiles");
    reload::reloaded(&mut server, MOD_ID);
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
    session
        .save("counter.pta", &original)
        .expect("the original compiles");
    reload::reloaded(&mut server, MOD_ID);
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
