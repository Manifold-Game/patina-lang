//! What one mod shows another, end to end (the surface batch): a component of the
//! belts mod changes its sibling's `pub var` through the setter its mod makes for it
//! (C3), and a component of a mod that depends on belts, naming the conveyor by an
//! `import … as` (D6, X1), reads that `pub var` and the conveyor's `pub let` through
//! the getters the belts mod makes for them (X4).
//!
//! Two mods: `patina-e2e-belts` (a `pub component Conveyor` with a `pub let speed`, a
//! `pub var load` and a `pub event loaded`, and a `Loader` that adds to the load and
//! tells the conveyor) and `patina-e2e-belt-watch`, which depends on it (a `Watch`
//! that, on the conveyor's `loaded`, copies its load and speed into synced vars).

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, home, ints, player_pack, write};

// A plain id: code names the mod (`import beltbelts.Conveyor`), and nothing decides
// yet how it names one whose id has a `-`.
const BELTS: &str = "beltbelts";
const WATCH: &str = "patina-e2e-belt-watch";
const PACK: &str = "patina-e2e-belt-holders";

fn a_mod(dir: &std::path::Path, id: &str, deps: &str, script: &str) {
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
    write(dir, "scripts/main.pta", script);
}

#[test]
fn a_pub_var_is_changed_in_its_mod_and_read_with_a_pub_let_by_another() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let belts = tmp.path().join(BELTS);
    a_mod(
        &belts,
        BELTS,
        "",
        "pub component Conveyor {
    pub let speed = 3
    pub var load = 0
    pub event loaded

    pub fn tell() {
        emit loaded
    }
}

component Loader {
    needs belt: Conveyor

    on use(user: Entity) {
        belt.load += 5
        belt.tell()
    }
}
",
    );
    let watch = tmp.path().join(WATCH);
    a_mod(
        &watch,
        WATCH,
        &format!("{BELTS} = \"^0.1\"\n"),
        &format!(
            "import {}.Conveyor as Belt

component Watch {{
    needs belt: Belt
    sync var seen = 0
    sync var fast = 0

    on belt.loaded {{
        seen = belt.load
        fast = belt.speed
    }}
}}
",
            BELTS
        ),
    );
    Session::open(&belts, &[])
        .build()
        .expect("the belts mod builds");
    Session::open(&watch, std::slice::from_ref(&belts))
        .build()
        .expect("the watch builds against it");

    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    write(
        &players,
        "data/archetypes/belt.ron",
        &format!(
            "Archetype(id: \"{PACK}:belt\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{BELTS}:conveyor\": (),
        \"{BELTS}:conveyor--settings\": (),
        \"{BELTS}:loader\": (),
        \"{WATCH}:watch\": (),
        \"{WATCH}:watch--public\": (),
    }})
"
        ),
    );

    let booted = ModTest::at(&watch)
        .with_dev_mod(&belts)
        .with_dev_mod(&players)
        .boot()
        .expect("the two mods boot");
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
    let belt = support::spawn(&mut server, &format!("{PACK}:belt"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();

    let seen = |server: &mut manifold_mod_test::Server| {
        ints(&support::part(
            server,
            belt,
            &format!("{WATCH}:watch--public"),
        ))
    };
    assert_eq!(seen(&mut server), [0, 0]);
    support::use_entity(&mut server, body, belt);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(
        seen(&mut server),
        [5, 3],
        "the loader changed its sibling's `pub var`, and the other mod read it and the `pub let`"
    );
    support::use_entity(&mut server, body, belt);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(seen(&mut server), [10, 3]);
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
