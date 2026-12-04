//! base-player's motions in Patina (base-lib-4), loaded as the pack, used by a
//! game's mod through their shortcuts: `user.motion.dash(along:, speed:, for:)` is
//! base-player's `extend Motions` function, called from the game as a free function
//! of base-player and run as it (K2c, Q8), which starts base-player's `Dash` (the
//! kind `base-player:dash`). `launch` and `leap` start base-player's `Launch` and
//! `Leap`, which arc on the body's gravity (`input.gravity`, the engine's E1: while a
//! motion runs the body's own gravity is suspended) and end when it lands.
//!
//! Each test's launcher stands 5 m west of the user, and its use moves them away from
//! it, east:
//! - `a_game_dashes_a_player_through_base_players_shortcut`: at 10 m/s for 1 s, most
//!   of 10 m.
//! - `a_game_launches_a_player_through_base_players_shortcut`: thrown up and east, the
//!   body rises, falls on base-player's gravity and lands east of where it was, the
//!   motion over.
//! - `a_game_leaps_a_player_through_base_players_shortcut`: a leap to a point 4 m
//!   east in half a second lands on it.

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, base_packs, home, player_pack, write};

const RUSH: &str = "patina-e2e-rush";
const PACK: &str = "patina-e2e-rush-things";

/// A session in which ada stands on a floor 5 m east of the game's launcher, whose
/// use runs `on_use` (statements on `user`, with `away` the way from the launcher to
/// them).
struct Rig {
    server: Server,
    ada: Presser,
    body: u64,
    launcher: u64,
    before: glam::Vec3,
    rate: u32,
    _tmp: tempfile::TempDir,
}

fn rig(on_use: &str) -> Rig {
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
        &format!(
            "// Moves whoever uses it away from it, through one of base-player's shortcuts.
component Launcher {{
    sync var launched = 0
    on use(user: Entity) {{
        launched += 1
        let away = (user.position - entity.position).normal
        {on_use}
    }}
}}
"
        ),
    );
    let base = base_packs(&["base-player"]);
    Session::open(&game, &base)
        .build()
        .unwrap_or_else(|e| panic!("the launcher builds against base-player: {e:#?}"));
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
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    // A presser: it sends an input tick every step, and a player's body starts a
    // queued motion at its next real input (a plain client sends none).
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
    let before = support::position(&mut server, body);
    let launcher = support::spawn(
        &mut server,
        &format!("{PACK}:launcher"),
        before - glam::Vec3::new(5.0, 0.0, 0.0),
    );
    server
        .step_with_pressers(&mut [], &mut [&mut ada], 2)
        .unwrap();
    Rig {
        server,
        ada,
        body,
        launcher,
        before,
        rate,
        _tmp: tmp,
    }
}

impl Rig {
    fn step(&mut self, ticks: u32) {
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.ada], ticks)
            .unwrap();
    }

    fn use_launcher(&mut self) {
        support::use_entity(&mut self.server, self.body, self.launcher);
    }

    fn position(&mut self) -> glam::Vec3 {
        support::position(&mut self.server, self.body)
    }

    /// The body's motion, as the engine holds it, for a failure's words.
    fn motion(&mut self) -> String {
        let body = self.body;
        self.server
            .with_world(move |world| {
                let e = manifold_ecs::Entity::from_bits(body).unwrap().0;
                world
                    .hecs_ref()
                    .get::<&manifold_ecs::Tracked<
                        manifold_player::components::active_motion::ActiveMotion,
                    >>(e)
                    .map(|m| format!("{:?}", m.get()))
                    .unwrap_or_else(|_| "no ActiveMotion".to_string())
            })
            .unwrap()
    }

    /// What a failure says: where the body went, the uses, the motion and problems.
    fn story(&mut self, after: glam::Vec3) -> String {
        let motion = self.motion();
        let problems = support::notices(&mut self.server);
        let launched = support::ints(&support::part(
            &mut self.server,
            self.launcher,
            &format!("{RUSH}:launcher--public"),
        ));
        format!(
            "from {} to {after}; launched {launched:?}; motion {motion}; {problems:#?}",
            self.before
        )
    }

    fn done(mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
        self.server.shutdown().unwrap();
    }
}

#[test]
fn a_game_dashes_a_player_through_base_players_shortcut() {
    let mut r = rig("user.motion.dash(along: away, speed: 10m/s, for: 1s)");
    r.use_launcher();
    let rate = r.rate;
    r.step(2 * rate);
    let after = r.position();
    let moved = after.x - r.before.x;
    assert!(
        (6.0..=11.0).contains(&moved),
        "dashed most of 10 m east: moved {moved} m, {}",
        r.story(after)
    );
    r.done();
}

/// Thrown at 6 m/s east and 10 m/s up, on base-player's 32 m/s²: up for about 0.31 s
/// (1.5 m high at a quarter second), down at about 0.63 s, some 3.75 m east.
#[test]
fn a_game_launches_a_player_through_base_players_shortcut() {
    let mut r = rig("let up: Vec3 = .up
        user.motion.launch(away * 6.0 + up * 10.0)");
    r.use_launcher();
    let rate = r.rate;
    r.step(rate / 4);
    let rising = r.position();
    assert!(
        rising.y - r.before.y > 0.8,
        "thrown up: at a quarter second {} m above, {}",
        rising.y - r.before.y,
        r.story(rising)
    );
    r.step(2 * rate);
    let landed = r.position();
    let moved = landed.x - r.before.x;
    assert!(
        (2.0..=6.0).contains(&moved),
        "landed east of where it was: moved {moved} m, {}",
        r.story(landed)
    );
    assert!(
        (landed.y - r.before.y).abs() < 0.3,
        "back on the floor: {} m off it, {}",
        landed.y - r.before.y,
        r.story(landed)
    );
    // Landed, the motion is over: the body stays where it came down.
    r.step(rate / 2);
    let still = r.position();
    assert!(
        (still - landed).length() < 0.2,
        "the launch ended on landing: moved on {} m, {}",
        (still - landed).length(),
        r.story(still)
    );
    r.done();
}

/// A leap to a point 4 m east in half a second: off at 8 m/s east and 8 m/s up (half
/// the fall of half a second under 32 m/s²), down on the point.
#[test]
fn a_game_leaps_a_player_through_base_players_shortcut() {
    let mut r = rig("user.motion.leap(toward: user.position + away * 4.0, for: 0.5s)");
    r.use_launcher();
    let rate = r.rate;
    r.step(rate / 4);
    let mid = r.position();
    assert!(
        mid.y - r.before.y > 0.5,
        "in the air at a quarter second: {} m up, {}",
        mid.y - r.before.y,
        r.story(mid)
    );
    r.step(2 * rate);
    let landed = r.position();
    let moved = landed.x - r.before.x;
    assert!(
        (3.0..=5.0).contains(&moved),
        "landed on the point 4 m east: moved {moved} m, {}",
        r.story(landed)
    );
    assert!(
        (landed.y - r.before.y).abs() < 0.3,
        "back on the floor: {} m off it, {}",
        landed.y - r.before.y,
        r.story(landed)
    );
    r.done();
}
