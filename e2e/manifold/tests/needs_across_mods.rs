//! K2a and K2b's events end to end (base-lib-1): a component needs another mod's
//! `pub` component on its entity, calls its `pub fn` there through the engine's calls
//! between mods, and hears its `pub event`. The base library's Hinge, Health and Button
//! are used this way (`needs hinge: Hinge`), once they move into base packs.
//!
//! Two mods: the door mod (`patina-e2e-doors`, a `pub component Hinge` with a `pub
//! event opened` and a `pub fn toggle`) and the game's (`patina-e2e-door`, which
//! depends on it: a `LockedDoor` that toggles the hinge when used, and a `DoorLog`
//! that counts the hinge's `opened`). A door carries all three; a door without the
//! hinge runs nothing. The log also reads the hinge's `pub var swings` (K2b), through
//! the function the door mod makes for it.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, home, ints, player_pack, write};

const DOORS: &str = "patina-e2e-doors";
const DOOR: &str = "patina-e2e-door";
const PACK: &str = "patina-e2e-door-holders";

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
fn a_component_needs_another_mods_and_hears_its_event() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let doors = tmp.path().join(DOORS);
    a_mod(
        &doors,
        DOORS,
        "",
        "pub component Hinge {
    sync var open = false
    pub var swings = 0
    pub event opened
    pub fn toggle() {
        open = !open
        swings += 1
        if open { emit opened }
    }
}
",
    );
    let door = tmp.path().join(DOOR);
    a_mod(
        &door,
        DOOR,
        &format!("{DOORS} = \"^0.1\"\n"),
        "component LockedDoor {
    needs hinge: Hinge
    on use(user: Entity) {
        hinge.toggle()
    }
}
component DoorLog {
    needs hinge: Hinge
    sync var heard = 0
    sync var swings_seen = 0
    on hinge.opened {
        heard += 1
        swings_seen = hinge.swings
    }
}
",
    );
    Session::open(&doors, &[])
        .build()
        .expect("the door mod builds");
    Session::open(&door, std::slice::from_ref(&doors))
        .build()
        .expect("the game's door builds against it");

    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    let archetype = |name: &str, parts: &[&str]| {
        let listed: String = parts
            .iter()
            .map(|p| format!("        \"{p}\": (),\n"))
            .collect();
        write(
            &players,
            &format!("data/archetypes/{name}.ron"),
            &format!(
                "Archetype(id: \"{PACK}:{name}\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
{listed}    }})
"
            ),
        );
    };
    let ours = [
        "patina-e2e-door:locked_door",
        "patina-e2e-door:door_log",
        "patina-e2e-door:door_log--public",
    ];
    let mut both = ours.to_vec();
    both.extend(["patina-e2e-doors:hinge", "patina-e2e-doors:hinge--public"]);
    archetype("door", &both);
    archetype("no_hinge", &ours);

    let booted = ModTest::at(&door)
        .with_dev_mod(&doors)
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
    let door_thing = support::spawn(&mut server, &format!("{PACK}:door"), at);
    let bare = support::spawn(&mut server, &format!("{PACK}:no_hinge"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();

    let open = |server: &mut manifold_mod_test::Server, e: u64| {
        support::part(server, e, "patina-e2e-doors:hinge--public")[0] == 1
    };
    let heard = |server: &mut manifold_mod_test::Server, e: u64| {
        ints(&support::part(
            server,
            e,
            "patina-e2e-door:door_log--public",
        ))
    };
    assert!(!open(&mut server, door_thing));
    support::use_entity(&mut server, body, door_thing);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert!(
        open(&mut server, door_thing),
        "the other mod's hinge opened"
    );
    assert_eq!(
        heard(&mut server, door_thing),
        [1, 1],
        "and its event was heard, its `pub var swings` read through its getter"
    );
    support::use_entity(&mut server, body, door_thing);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert!(!open(&mut server, door_thing), "closed");
    assert_eq!(
        heard(&mut server, door_thing),
        [1, 1],
        "closing raises nothing"
    );

    // Without the hinge the door runs nothing: no call, no problem.
    support::use_entity(&mut server, body, bare);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(heard(&mut server, bare), [0, 0]);
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
