//! A motion's step sees its player's buttons [P4, revised] on a real server, pressed
//! by a predicting player (unit r8/harness): the players' pack gives the body jump,
//! sprint and sneak keys of its own (`support::body_keys`), as base-player's body
//! reads its own.
//!
//! - `a_motions_step_reads_jump_sprint_and_sneak_presses`: a use of the game's wheel
//!   starts `Buttons` on the user, whose step answers each button as a power of two
//!   upward (`jumped` 1, `jumping` 2, `sprinting` 4, `sneaking` 8), the crate test
//!   `motion_step.rs::a_step_reads_the_players_input`'s motion. Held jump reads 3 on
//!   the press's step and 2 after it; sprint 4; sneak 8; sprint and sneak 12; nothing 0.

mod support;

use manifold_ecs::Entity;
use manifold_mod_test::{ModTest, PresserOptions, ServeOptions};
use support::{Session, body_keys, home, player_pack, write};

const GAME: &str = "patina-e2e-r8-keys";
const PACK: &str = "patina-e2e-r8-keys-things";

/// The body's velocity, up.
fn rising(server: &mut manifold_mod_test::Server, body: u64) -> f32 {
    server
        .with_world(move |world| {
            world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<manifold_player::components::Velocity>>(
                    Entity::from_bits(body).unwrap().0,
                )
                .unwrap()
                .get()
                .0
                .y
        })
        .unwrap()
}

#[test]
fn a_motions_step_reads_jump_sprint_and_sneak_presses() {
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
wasm = \"keys.component.wasm\"
data_format = 1

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &game,
        "scripts/wheel.pta",
        "// Each button its player holds, as a power of two upward.
struct Buttons: Motion {
    fn step(body: Body, input: StepInput) -> Step {
        let up: Vec3 = .up
        var v = up * 0.0
        if input.jumped {
            v = v + up * 1.0
        }
        if input.jumping {
            v = v + up * 2.0
        }
        if input.sprinting {
            v = v + up * 4.0
        }
        if input.sneaking {
            v = v + up * 8.0
        }
        return .keep(v)
    }
}

// Whoever uses it runs `Buttons` for a minute.
component Wheel {
    on use(user: Entity) {
        user.motion.start(Buttons(), until: .after(60s))
    }
}
",
    );
    Session::open(&game, &[])
        .build()
        .expect("the wheel builds against an engine that sends a step its input");
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], true);
    body_keys(&players, PACK);
    write(
        &players,
        "data/archetypes/wheel.ron",
        &format!(
            "Archetype(id: \"{PACK}:wheel\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{GAME}:wheel\": (),
    }})
"
        ),
    );
    let booted = ModTest::at(&game)
        .with_dev_mod(&players)
        .boot()
        .expect("the wheel and the pack boot");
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
    server
        .step_with_pressers(&mut [], &mut [&mut ada], rate)
        .unwrap();
    let start = support::position(&mut server, body);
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
        .step_with_pressers(&mut [], &mut [&mut ada], 4)
        .unwrap();
    // Each phase: the keys held for six ticks, and what each tick's step answered.
    let key = |k: &str| format!("{PACK}:{k}");
    let mut phase = |held: &[String]| -> Vec<i32> {
        let held: Vec<&str> = held.iter().map(String::as_str).collect();
        let mut seen = Vec::new();
        for _ in 0..6 {
            if held.is_empty() {
                ada.idle();
            } else {
                ada.hold(&held).expect("the pack declares its keys");
            }
            server
                .step_with_pressers(&mut [], &mut [&mut ada], 1)
                .unwrap();
            seen.push(rising(&mut server, body).round() as i32);
        }
        seen
    };
    let idle = phase(&[]);
    let jump = phase(&[key("jump")]);
    let sprint = phase(&[key("sprint")]);
    let sneak = phase(&[key("sneak")]);
    let both = phase(&[key("sprint"), key("sneak")]);
    let after = phase(&[]);
    eprintln!(
        "idle {idle:?}, jump {jump:?}, sprint {sprint:?}, sneak {sneak:?}, both {both:?}, after {after:?}"
    );
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    assert_eq!(idle.last(), Some(&0), "no button: {idle:?}");
    assert!(
        jump.contains(&3) && jump.last() == Some(&2),
        "jump: 3 (jumped and jumping) at the press, then 2 (jumping): {jump:?}"
    );
    assert_eq!(
        jump.iter().filter(|v| **v == 3).count(),
        1,
        "jumped only at the press: {jump:?}"
    );
    assert_eq!(sprint.last(), Some(&4), "sprinting: {sprint:?}");
    assert_eq!(sneak.last(), Some(&8), "sneaking: {sneak:?}");
    assert_eq!(both.last(), Some(&12), "sprinting and sneaking: {both:?}");
    assert_eq!(after.last(), Some(&0), "let go: {after:?}");
    server.shutdown().unwrap();
}
