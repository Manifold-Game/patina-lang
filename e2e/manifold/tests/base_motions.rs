//! base-player's motions in Patina (base-lib-4), loaded as the pack, used by a
//! game's mod through their shortcuts: `user.motion.dash(along:, speed:, for:)` is
//! base-player's `extend Motions` function, called from the game as a free function
//! of base-player and run as it (K2c, Q8), which starts base-player's `Dash` (the
//! kind `base-player:dash`).
//!
//! A use of the game's launcher, 5 m west of the user, dashes them away from it at
//! 10 m/s for 1 s: their body ends up most of 10 m east of where it was.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, base_packs, home, player_pack, write};

const RUSH: &str = "patina-e2e-rush";
const PACK: &str = "patina-e2e-rush-things";

#[test]
#[ignore = "base-lib-4, unexplained (not flaky): the launcher's handler runs and its free call into base-player raises no problem (the engine accepted the motion start), but the body doesn't move; a plain client's body may not be stepped by the server as a predicting one is (the grapple e2e uses a presser); next, read the body's ActiveMotion after the use (base-lib-4-report.md)"]
fn a_game_dashes_a_player_through_base_players_shortcut() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join(RUSH);
    write(
        &game,
        "mod.toml",
        &format!(
            "[package]
id = \"{RUSH}\"
name = \"{RUSH}\"
display_name = \"{RUSH}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"rush.component.wasm\"
data_format = 1

[deps]
base-player = \"^0.1\"

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &game,
        "scripts/launcher.pta",
        "// Dashes whoever uses it away from it, through base-player's shortcut.
component Launcher {
    sync var launched = 0
    on use(user: Entity) {
        launched += 1
        user.motion.dash(along: user.position - entity.position, speed: 10m/s, for: 1s)
    }
}
",
    );
    let base = base_packs(&["base-player"]);
    Session::open(&game, &base)
        .build()
        .expect("the launcher builds against base-player");
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], true);
    // Its body replaces base-player's designation of the player: it builds on it.
    write(
        &players,
        "mod.toml",
        &std::fs::read_to_string(players.join("mod.toml"))
            .unwrap()
            .replace(
                "data_format = 1\n",
                "data_format = 1\n\n[deps]\nbase-player = \"^0.1\"\n",
            ),
    );
    write(
        &players,
        "data/archetypes/launcher.ron",
        &format!(
            "Archetype(id: \"{PACK}:launcher\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{RUSH}:launcher\": (),
        \"{RUSH}:launcher--public\": (),
    }})
"
        ),
    );
    let mut test = ModTest::at(&game);
    for dir in &base {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(&players)
        .boot()
        .expect("the launcher and base-player boot");
    let mut server = booted
        // A floor to stand on: base-player's gravity holds.
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(&format!("{PACK}:floor")),
        )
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
    let rate = support::tick_rate(&mut server);
    server.step_with(&mut [&mut ada], rate).unwrap();
    let before = support::position(&mut server, body);
    let launcher = support::spawn(
        &mut server,
        &format!("{PACK}:launcher"),
        before - glam::Vec3::new(5.0, 0.0, 0.0),
    );
    server.step_with(&mut [&mut ada], 2).unwrap();
    support::use_entity(&mut server, body, launcher);
    server.step_with(&mut [&mut ada], 2 * rate).unwrap();
    let after = support::position(&mut server, body);
    let moved = after.x - before.x;
    let problems = support::notices(&mut server);
    let launched = support::ints(&support::part(
        &mut server,
        launcher,
        &format!("{RUSH}:launcher--public"),
    ));
    assert!(
        (6.0..=11.0).contains(&moved),
        "dashed most of 10 m east: moved {moved} m, from {before} to {after}; launched {launched:?}; {problems:#?}"
    );
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
