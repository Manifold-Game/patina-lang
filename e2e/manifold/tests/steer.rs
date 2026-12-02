//! A motion steered by its player's keys (P4 revised, 2026-12-01; the engine's
//! `motion_step_input`): a step reads `input.move`, where the movement keys point in
//! the world, every step on a real server.
//!
//! A use of the game's wheel starts `Steer` on the user: for three seconds the body
//! moves where its keys point at 6 m/s. Facing north (yaw 0, −Z), the player holds
//! forward for a second, then right for a second: the body goes most of 6 m north,
//! then most of 6 m east.

mod support;

use manifold_mod_test::{ModTest, PresserOptions, ServeOptions};
use support::{Session, base_packs, home, player_pack, write};

const GAME: &str = "patina-e2e-steer";
const PACK: &str = "patina-e2e-steer-things";

#[test]
fn a_motion_moves_where_its_players_keys_point() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join(GAME);
    write(
        &game,
        "mod.toml",
        &format!(
            "[package]
id = \"{GAME}\"
name = \"{GAME}\"
display_name = \"{GAME}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"steer.component.wasm\"
data_format = 1

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &game,
        "scripts/wheel.pta",
        "// Moves the body where its player's keys point, as fast as `speed`.
struct Steer: Motion {
    speed: speed

    fn step(body: Body, input: StepInput) -> Step {
        return .keep(input.move * speed)
    }
}

// Whoever uses it is steered for three seconds.
component Wheel {
    sync var used = 0
    on use(user: Entity) {
        used += 1
        user.motion.start(Steer(speed: 6m/s), until: .after(3s))
    }
}
",
    );
    let base = base_packs(&["base-player"]);
    Session::open(&game, &base)
        .build()
        .expect("the wheel builds against an engine that sends a step its input");
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], true);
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
        "data/archetypes/wheel.ron",
        &format!(
            "Archetype(id: \"{PACK}:wheel\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{GAME}:wheel\": (),
        \"{GAME}:wheel--public\": (),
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
        .expect("the wheel and base-player boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut ada = server
        .join_presser(
            "ada",
            PresserOptions {
                latency_ticks: 0,
                predict_movement: false,
            },
        )
        .expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server
            .step_with_pressers(&mut [], &mut [&mut ada], 1)
            .unwrap();
    }
    let body = body.expect("ada's body");
    let rate = support::tick_rate(&mut server);
    ada.look(0.0, 0.0);
    server
        .step_with_pressers(&mut [], &mut [&mut ada], rate)
        .unwrap();
    let start = support::position(&mut server, body);
    // The wheel well behind her, so walking never reaches it.
    let wheel = support::spawn(
        &mut server,
        &format!("{PACK}:wheel"),
        start + glam::Vec3::new(0.0, 0.0, 20.0),
    );
    server
        .step_with_pressers(&mut [], &mut [&mut ada], 2)
        .unwrap();
    support::use_entity(&mut server, body, wheel);
    server
        .step_with_pressers(&mut [], &mut [&mut ada], 2)
        .unwrap();
    let before = support::position(&mut server, body);
    // A second of forward: north, −Z.
    ada.steer(0.0, 1.0, 0.0);
    server
        .step_with_pressers(&mut [], &mut [&mut ada], rate)
        .unwrap();
    let mid = support::position(&mut server, body);
    // A second of right: east, +X.
    ada.steer(1.0, 0.0, 0.0);
    server
        .step_with_pressers(&mut [], &mut [&mut ada], rate)
        .unwrap();
    let after = support::position(&mut server, body);
    ada.steer(0.0, 0.0, 0.0);
    let problems = support::notices(&mut server);
    let used = support::ints(&support::part(
        &mut server,
        wheel,
        &format!("{GAME}:wheel--public"),
    ));
    let north = before.z - mid.z;
    let east = after.x - mid.x;
    let drift = (mid.x - before.x).abs() + (after.z - mid.z).abs();
    assert!(
        (4.0..=7.0).contains(&north) && (4.0..=7.0).contains(&east) && drift < 1.0,
        "forward then right: {north} m north, then {east} m east, {drift} m off the keys; \
         {before} -> {mid} -> {after}; used {used:?}; {problems:#?}"
    );
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
