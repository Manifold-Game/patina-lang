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
//! - `a_game_glides_a_player_through_base_players_shortcut`: placed 10 m up, the body
//!   glides down at base-player's 2 m/s, not falling; held forward it flies north;
//!   it lands and the glide is over (the owner's decisions, 2026-12-04).
//! - `a_game_starts_base_players_dash_itself`: the launcher starts base-player's
//!   `Dash` itself (`user.motion.start(Dash(…), until:)`), still base-player's kind
//!   (K1c).
//! - `a_game_starts_base_players_dash_itself_predicted`: a press of the game's Dash,
//!   on the presser's own body, starts base-player's `Dash` from predicted code: the
//!   presser's body moves at once, and the server's stands where the presser's
//!   prediction did after each input tick (K1c).

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, base_packs, home, player_pack, write};

const RUSH: &str = "patina-e2e-rush";
const PACK: &str = "patina-e2e-rush-things";
/// The game's Dash, which its `Dasher` hears predicted.
const DASH: &str = "patina-e2e-rush:dash";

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
    rig_with(on_use, false)
}

/// The rig, and with `dasher` the game's `Dasher` on ada's body, which starts
/// base-player's `Dash` itself on a press of the game's Dash, predicted: ada's machine
/// then predicts her body's movement.
fn rig_with(on_use: &str, dasher: bool) -> Rig {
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
    if dasher {
        write(
            &game,
            "scripts/dasher.pta",
            &format!(
                "// Dashes its body north on a press of Dash: base-player's `Dash`, started by
// the game itself, on the presser's machine at once and on the server (K1c).
component Dasher {{
    sync var dashes = 0
    predicted on press(@{DASH}) {{
        dashes += 1
        let north: Vec3 = .north
        entity.motion.start(Dash(along: north, speed: 10m/s), until: .after(1s))
    }}
}}
"
            ),
        );
        write(
            &game,
            "data/declarations/actions.ron",
            &format!(
                "// Dash: a Simulation button, so a press reaches the server in the player's
// input frames and a predicted handler hears it on both machines.
[
    (
        key: \"{DASH}\",
        kind: Button,
        scope: Simulation,
        contexts: [],
        defaults: [(slot: KBM0, binding_ron: \"Key(KeyG)\", host: Any)],
        category: Some(\"abilities\"),
        order: 20,
        sampling: State,
        accumulation: None,
        consume: true,
        a11y: (toggle: false, repeat_to_hold: None),
        remappable: true,
        shares_with: [],
        command: None,
        processors_ron: [],
    ),
]
"
            ),
        );
    }
    let base = base_packs(&["base-player"]);
    Session::open(&game, &base)
        .build()
        .unwrap_or_else(|e| panic!("the launcher builds against base-player: {e:#?}"));
    let players = tmp.path().join(PACK);
    let dasher_parts = [
        format!("{RUSH}:dasher"),
        format!("{RUSH}:dasher--public"),
    ];
    let parts: Vec<&str> = if dasher {
        dasher_parts.iter().map(String::as_str).collect()
    } else {
        Vec::new()
    };
    player_pack(&players, PACK, &parts, true);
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
                predict_movement: dasher,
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

/// Placed 10 m up, ada glides: down at base-player's 2 m/s, not falling (on its
/// 32 m/s² she would be down in 0.8 s); held forward (north, facing yaw 0) she flies
/// most of base-player's 8 m/s north, turning to it at 16 m/s²; let go, she lands and
/// the glide is over.
#[test]
fn a_game_glides_a_player_through_base_players_shortcut() {
    let mut r = rig("user.motion.glide()");
    let rate = r.rate;
    let high = r.before + glam::Vec3::new(0.0, 10.0, 0.0);
    support::place(&mut r.server, r.body, high);
    r.ada.look(0.0, 0.0);
    r.use_launcher();
    r.step(rate);
    let gliding = r.position();
    let dropped = high.y - gliding.y;
    assert!(
        (0.5..=4.0).contains(&dropped),
        "glided down, not fallen: {dropped} m in a second, {}",
        r.story(gliding)
    );
    let drift = glam::Vec2::new(gliding.x - high.x, gliding.z - high.z).length();
    assert!(
        drift < 1.0,
        "no key held, no way across: drifted {drift} m, {}",
        r.story(gliding)
    );
    r.ada.steer(0.0, 1.0, 0.0);
    r.step(rate);
    let steered = r.position();
    let north = gliding.z - steered.z;
    assert!(
        (3.0..=8.5).contains(&north),
        "held forward, flew north: {north} m in a second, {}",
        r.story(steered)
    );
    assert!(
        steered.y > r.before.y + 2.0,
        "still in the air: {} m up, {}",
        steered.y - r.before.y,
        r.story(steered)
    );
    r.ada.steer(0.0, 0.0, 0.0);
    r.step(5 * rate);
    let landed = r.position();
    assert!(
        (landed.y - r.before.y).abs() < 0.3,
        "landed on the floor: {} m off it, {}",
        landed.y - r.before.y,
        r.story(landed)
    );
    r.step(rate / 2);
    let still = r.position();
    assert!(
        (still - landed).length() < 0.3,
        "the glide ended on landing: moved on {} m, {}",
        (still - landed).length(),
        r.story(still)
    );
    r.done();
}

/// The launcher starts base-player's `Dash` itself, not through its shortcut: still
/// base-player's kind, run by base-player's step (K1c).
#[test]
fn a_game_starts_base_players_dash_itself() {
    let mut r = rig("user.motion.start(Dash(along: away, speed: 10m/s), until: .after(1s))");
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

/// A press of the game's Dash: its `Dasher`, on the presser's own body, starts
/// base-player's `Dash` from predicted code (K1c). The presser's body moves north at
/// once by its own prediction, the server's follows, and after each input tick the
/// server's body stood where the presser's prediction did; nothing is undone.
#[test]
fn a_game_starts_base_players_dash_itself_predicted() {
    let mut r = rig_with("user.motion.dash(along: away, speed: 1m/s, for: 0.1s)", true);
    let rate = r.rate;
    r.ada.look(0.0, 0.0);
    r.step(10);
    r.ada.predict_from_now().unwrap();
    r.step(10);
    let start = r.ada.position();
    let mut ticks = vec![r.ada.press(DASH).unwrap()];
    for _ in 0..(rate + rate / 2) {
        ticks.push(r.ada.next_input_tick());
        r.step(1);
    }
    let predicted = r.ada.position();
    let north = start.z - predicted.z;
    assert!(
        (6.0..=11.0).contains(&north),
        "dashed most of 10 m north on the presser: {north} m, {}",
        r.story(predicted)
    );
    let on_server = r.position();
    assert!(
        (on_server - predicted).length() < 0.05,
        "the server's body where the presser's is: {on_server} and {predicted}, {}",
        r.story(on_server)
    );
    let pairs: Vec<(u64, glam::Vec3, glam::Vec3)> = ticks
        .iter()
        .filter_map(|t| Some((*t, r.ada.predicted_at(*t)?, r.ada.server_at(*t)?)))
        .collect();
    assert!(
        pairs.len() as u32 > rate / 2,
        "the server's positions arrived: {}",
        pairs.len()
    );
    for (t, p, s) in &pairs {
        assert!(
            (*p - *s).length() < 1e-3,
            "input tick {t}: the presser predicted {p:?}, the server played {s:?}"
        );
    }
    let dashes = support::ints(&support::part(
        &mut r.server,
        r.body,
        &format!("{RUSH}:dasher--public"),
    ));
    assert_eq!(dashes, [1], "the server heard the press once");
    assert!(r.ada.take_undone().is_empty(), "nothing undone");
    let divergences = r.ada.divergences();
    assert!(divergences.is_empty(), "no divergence: {divergences:#?}");
    r.done();
}
