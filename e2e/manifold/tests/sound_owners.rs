//! A mod plays only its own sounds, its dependencies' and its dependents' (docs/
//! decisions.md, "Safety is the host's to enforce"): the host refuses another mod's
//! sound by who declared it.
//!
//! Two bells play the stand-ins' `@base:frost_cast` when used. The friend's mod lists
//! `base-standins` under `[deps]`. The loner's is built listing it too (the compiler
//! refuses another mod's key otherwise, P0606) and then loaded without it, as a
//! component the compiler never checked would be: the host's check is what stands.
//! Ada uses each: she hears the friend's, and the loner's run fails at the refused
//! sound, unheard.

mod support;

use std::path::Path;

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, home, player_pack, repo, write};

const LONER: &str = "patina-r7-engine-levers";
const FRIEND: &str = "patina-r7-engine-levers-friend";
const PACK: &str = "patina-r7-engine-levers-bells";
const CAST: &str = "base:frost_cast";

fn bell(dir: &Path, id: &str, deps: &str) {
    write(
        dir,
        "mod.toml",
        &format!(
            "[package]
id = \"{id}\"
name = \"{id}\"
display_name = \"{id}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"{}.component.wasm\"
data_format = 1

[deps]
{deps}
[runtime]
memory = \"scratch\"
",
            id.replace('-', "_")
        ),
    );
    write(
        dir,
        "scripts/bell.pta",
        "// Rings the stand-ins' cast sound when used.
component Bell {
    sync var rung = 0
    on use(user: Entity) {
        rung += 1
        entity.play_sound(@base:frost_cast)
    }
}
",
    );
}

fn heard(client: &Client, cast: u32) -> usize {
    client
        .sound_events()
        .iter()
        .filter(|s| s.event == cast)
        .count()
}

fn step(server: &mut Server, ada: &mut Client, ticks: u32) {
    server.step_with(&mut [ada], ticks).unwrap();
}

#[test]
fn a_mod_plays_its_own_and_its_dependencies_sounds_and_no_others() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let standins = repo().join("tests/mods/base-standins");
    let loner = tmp.path().join(LONER);
    bell(&loner, LONER, "base-standins = \"^0.1\"\n");
    let friend = tmp.path().join(FRIEND);
    bell(&friend, FRIEND, "base-standins = \"^0.1\"\n");
    for dir in [&loner, &friend] {
        Session::open(dir, std::slice::from_ref(&standins))
            .build()
            .unwrap_or_else(|e| panic!("{} builds: {e:#?}", dir.display()));
    }
    // The loner loads without the dependency its code was built with.
    bell(&loner, LONER, "");
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[], true);
    for (name, id) in [("loner", LONER), ("friend", FRIEND)] {
        write(
            &pack,
            &format!("data/archetypes/{name}.ron"),
            &format!(
                "Archetype(id: \"{PACK}:{name}\", persistence: Session,
    components: {{
        \"manifold-sim:position\": (),
        \"{id}:bell\": (),
        \"{id}:bell--public\": (),
    }})
"
            ),
        );
    }
    let mut server = ModTest::at(&loner)
        .with_dev_mod(&friend)
        .with_dev_mod(&standins)
        .with_dev_mod(&pack)
        .boot()
        .expect("the bells boot")
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    step(&mut server, &mut ada, 40);
    let body =
        support::body_of(&mut server, ada.player_id().expect("ada's id")).expect("ada's body");
    let at = support::position(&mut server, body);
    let friends = support::spawn(
        &mut server,
        &format!("{PACK}:friend"),
        at + glam::Vec3::new(2.0, 0.0, 0.0),
    );
    let loners = support::spawn(
        &mut server,
        &format!("{PACK}:loner"),
        at + glam::Vec3::new(-2.0, 0.0, 0.0),
    );
    step(&mut server, &mut ada, 4);
    let cast = server
        .sound_event_id(CAST)
        .unwrap()
        .expect("the cast is a sound event");
    assert_eq!(heard(&ada, cast), 0);

    // The friend lists the stand-ins: its bell is heard.
    support::use_entity(&mut server, body, friends);
    step(&mut server, &mut ada, 10);
    assert_eq!(
        support::first_int(&mut server, friends, &format!("{FRIEND}:bell--public")),
        1
    );
    assert_eq!(heard(&ada, cast), 1, "the friend's bell is heard");

    // The loner doesn't: the host refuses the sound, which fails its run (nothing of
    // it stands, its count included), and no one hears it.
    support::use_entity(&mut server, body, loners);
    step(&mut server, &mut ada, 10);
    assert_eq!(
        support::first_int(&mut server, loners, &format!("{LONER}:bell--public")),
        0,
        "the loner's run failed"
    );
    assert_eq!(heard(&ada, cast), 1, "and no one heard it");
    let problems = support::notices(&mut server);
    eprintln!("{problems:#?}");
    assert!(
        problems
            .iter()
            .any(|p| p.contains(LONER) && p.contains("not-a-dependency")),
        "the refusal is the loner's problem: {problems:#?}"
    );

    // The friend's again, to show the loner's refusal stopped nothing else.
    support::use_entity(&mut server, body, friends);
    step(&mut server, &mut ada, 10);
    assert_eq!(heard(&ada, cast), 2);
    drop(ada);
    server.shutdown().unwrap();
}
