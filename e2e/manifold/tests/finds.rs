//! A search past the engine's 4,096 (final list D01, the compiler's half): a
//! `nearby` that matches more than 4,096 things fails the run at its line, in the
//! engine's limit, and is never cut short. Before, the compiler asked the engine for
//! exactly 4,096, which the engine answers as asked: 5,000 near came back as 4,096
//! and nothing was said. Inside a timer the refusal is no tick limit either: the
//! timer fails, and is not quietly due again every tick.
//!
//! A counter counts the markers within 60 m twice a second.

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, home, ints, player_pack, write};

const MOD: &str = "patina-e2e-finds";
const PACK: &str = "patina-e2e-finds-things";

const SCRIPT: &str = "// A thing to be found.
component Marker {
    var n = 0
}

// It counts the markers near it, twice a second.
component Counter {
    let rate = 2/s
    sync var runs = 0
    sync var seen = -1

    on every 1 / rate {
        seen = entity.nearby(Marker, within: 60m).count
        runs += 1
    }
}
";

/// `n` markers in rows of 100, a quarter metre apart, from `at` + (2, 0, 2): all
/// within 60 m of a counter at `at`. One `with_world`, so 5,000 spawn in one go.
fn markers(server: &mut Server, at: glam::Vec3, from: usize, n: usize) {
    let archetype = format!("{PACK}:marker");
    server
        .with_world(move |world| {
            let templates = std::sync::Arc::clone(
                &world.resource::<std::sync::Arc<manifold_engine::archetype::ArchetypeTemplates>>(),
            );
            let id = templates.id(&archetype).expect("the marker's archetype");
            for i in from..from + n {
                let params = manifold_engine::archetype::SpawnParams {
                    position: at
                        + glam::Vec3::new(
                            2.0 + (i % 100) as f32 * 0.25,
                            0.0,
                            2.0 + (i / 100) as f32 * 0.25,
                        ),
                    ..Default::default()
                };
                manifold_engine::archetype::spawn_archetype(world, id, params).expect("it spawns");
            }
        })
        .unwrap();
}

#[test]
fn a_search_past_4096_fails_at_its_line_and_is_never_cut_short() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(
        &dir,
        "mod.toml",
        &format!(
            "[package]
id = \"{MOD}\"
name = \"{MOD}\"
display_name = \"{MOD}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"finds.component.wasm\"
data_format = 1

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(&dir, "scripts/counter.pta", SCRIPT);
    let mut session = Session::open(&dir, &[]);
    session.build().expect("the counter builds");

    let things = tmp.path().join(PACK);
    player_pack(&things, PACK, &[], false);
    for (name, parts) in [
        (
            "counter",
            format!("\"{MOD}:counter\": (), \"{MOD}:counter--public\": (),"),
        ),
        ("marker", format!("\"{MOD}:marker\": (),")),
    ] {
        write(
            &things,
            &format!("data/archetypes/{name}.ron"),
            &format!(
                "Archetype(id: \"{PACK}:{name}\", persistence: Session,
    components: {{
        \"manifold-sim:position\": (),
        {parts}
    }})
"
            ),
        );
    }
    let booted = ModTest::at(&dir)
        .with_dev_mod(&things)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let at =
        support::position(&mut server, body.expect("ada's body")) + glam::Vec3::new(0.0, 0.0, 6.0);
    let counter = support::spawn(&mut server, &format!("{PACK}:counter"), at);
    let held = |server: &mut Server| {
        ints(&support::part(
            server,
            counter,
            &format!("{MOD}:counter--public"),
        ))
    };

    // A hundred near: each count is all of them.
    markers(&mut server, at, 0, 100);
    server.step_with(&mut [&mut ada], 40).unwrap();
    let [runs, seen] = held(&mut server)[..] else {
        panic!("runs and seen")
    };
    assert!(
        runs >= 1,
        "the timer ran: {:?}",
        support::notices(&mut server)
    );
    assert_eq!(seen, 100, "{:?}", support::notices(&mut server));
    assert!(
        support::problems(&mut server).is_empty(),
        "{:?}",
        support::notices(&mut server)
    );

    // Five thousand near: the search fails at its line, saying the limit. Nothing
    // is cut to 4,096, and the timer fails rather than waiting for a tick with room.
    markers(&mut server, at, 100, 4_900);
    server.step_with(&mut [&mut ada], 40).unwrap();
    let [after, seen] = held(&mut server)[..] else {
        panic!("runs and seen")
    };
    assert_ne!(seen, 4_096, "a search past 4,096 is not cut short");
    assert_eq!(seen, 100, "the failed runs changed nothing");
    assert_eq!(after, runs, "no run got past the search");
    let notices = support::notices(&mut server);
    assert!(
        notices
            .iter()
            .any(|n| n.contains("more than 4,096 things found")),
        "the refusal says the limit: {notices:#?}"
    );
}
