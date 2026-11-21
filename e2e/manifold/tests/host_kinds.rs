//! The handler mask's two halves in the engine (`specs/host-kinds-wide-compiler.brief.md`):
//! one handler system that hears an entity event (a use, from the mask's entity half)
//! and a host event (a script event, from its host half). On an engine with
//! `host_kinds_wide` the entity half starts at bit 64 (declarations v17); before it, at
//! 32. The same mod is heard alike on both: the test runs against whichever engine the
//! `engine` link is.
//!
//! A lever, used, counts its pulls and raises `pulled`; a bell on the same entity needs
//! the lever and counts what it hears.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, home, ints, player_pack, write};

const MOD: &str = "patina-e2e-kinds";
const PACK: &str = "patina-e2e-kinds-things";

const SCRIPT: &str = "// A lever: a use (an entity event) counts a pull and raises `pulled`.
component Lever {
    sync var pulls = 0
    event pulled

    on use(other) {
        pulls += 1
        emit pulled
    }
}

// A bell on the lever's entity: it hears `pulled` (a host event, the script events').
component Bell {
    needs lever: Lever
    sync var rung = 0

    on lever.pulled {
        rung += 1
    }
}
";

#[test]
fn one_system_hears_an_entity_event_and_a_host_event() {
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
wasm = \"kinds.component.wasm\"
data_format = 1

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(&dir, "scripts/lever.pta", SCRIPT);
    let mut session = Session::open(&dir, &[]);
    session.build().expect("the lever builds");

    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    write(
        &players,
        "data/archetypes/lever.ron",
        &format!(
            "Archetype(id: \"{PACK}:lever\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"manifold-sim:yaw\": (),
        \"{MOD}:lever\": (),
        \"{MOD}:lever--public\": (),
        \"{MOD}:bell\": (),
        \"{MOD}:bell--public\": (),
    }})
"
        ),
    );
    let booted = ModTest::at(&dir)
        .with_dev_mod(&players)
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
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let lever = support::spawn(&mut server, &format!("{PACK}:lever"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();

    for n in 1..=2 {
        support::use_entity(&mut server, body, lever);
        server.step_with(&mut [&mut ada], 4).unwrap();
        let pulls = ints(&support::part(
            &mut server,
            lever,
            &format!("{MOD}:lever--public"),
        ));
        let rung = ints(&support::part(
            &mut server,
            lever,
            &format!("{MOD}:bell--public"),
        ));
        assert_eq!(
            (pulls, rung),
            (vec![n], vec![n]),
            "use {n}: the entity event and the host event both heard; {:?}",
            support::problems(&mut server)
        );
    }
}
