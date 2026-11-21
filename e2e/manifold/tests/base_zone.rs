//! base-logic's `Zone` in Patina (base-lib-4), loaded as the pack, used by a game's
//! mod through a setting typed by it (`let hill: Zone`, K2d): the game calls the
//! zone's function on the placed thing the setting points at (`hill.holds(user)`).
//! Its key is `base:zone` (K1). `only_team` waits on lists of players (FL C01).
//!
//! A judge, used by ada: she stands in the hill (1); then 20 m away (still 1).

mod support;

use manifold_engine::dyn_value::DynScalar;
use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, base_packs, home, ints, player_pack, write};

const HILL: &str = "patina-e2e-hill";
const PACK: &str = "patina-e2e-hill-things";

#[test]
fn a_game_asks_base_zone_through_a_setting() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join(HILL);
    write(
        &game,
        "mod.toml",
        &format!(
            "[package]
id = \"{HILL}\"
name = \"{HILL}\"
display_name = \"{HILL}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"hill.component.wasm\"
data_format = 1

[deps]
base-logic = \"^0.1\"

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &game,
        "scripts/judge.pta",
        "// Asks the hill whether the user stands in it.
component Judge {
    let hill: Zone
    sync var holds = 0
    on use(user: Player) {
        if hill.holds(user) { holds += 1 }
    }
}
",
    );
    let base = base_packs(&["base-logic"]);
    Session::open(&game, &base)
        .build()
        .expect("the judge builds against base-logic");
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    for (name, parts) in [
        (
            "judge",
            vec![
                format!("{HILL}:judge"),
                format!("{HILL}:judge--settings"),
                format!("{HILL}:judge--public"),
            ],
        ),
        (
            "hill",
            vec!["base:zone".to_string(), "base:zone--settings".to_string()],
        ),
    ] {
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
    }
    let mut test = ModTest::at(&game);
    for dir in &base {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(&players)
        .boot()
        .expect("the judge and the base packs boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let player = ada.player_id().expect("accepted");
    let mut body = None;
    for _ in 0..400 {
        body = support::body_of(&mut server, player);
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let judge = support::spawn(&mut server, &format!("{PACK}:judge"), at);
    let hill = support::spawn(&mut server, &format!("{PACK}:hill"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    let hill_id = support::durable(&mut server, hill);
    support::set_setting(
        &mut server,
        judge,
        &format!("{HILL}:judge--settings"),
        0,
        DynScalar::I64(hill_id as i64),
    );
    server.step_with(&mut [&mut ada], 2).unwrap();
    let public = |server: &mut manifold_mod_test::Server| {
        ints(&support::part(
            server,
            judge,
            &format!("{HILL}:judge--public"),
        ))
    };
    support::use_entity(&mut server, body, judge);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(public(&mut server), [1], "she stands in the hill");
    support::place(&mut server, body, at + glam::Vec3::new(20.0, 0.0, 0.0));
    server.step_with(&mut [&mut ada], 4).unwrap();
    support::use_entity(&mut server, body, judge);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(public(&mut server), [1], "20 m away: not in it");
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
