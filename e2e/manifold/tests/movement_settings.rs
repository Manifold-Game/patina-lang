//! P4's second lever, movement settings, on a running engine: `entity.movement.gravity`
//! is a player's body's gravity scale (`motion.set-gravity-scale`), set by server
//! code, applied from the player's next press and predicted from there.
//! - `a_game_lowers_a_players_gravity_and_her_throw_flies_higher`: a launcher throws
//!   ada up at 6 m/s through base-player's `launch`; the second use first sets her
//!   gravity to a quarter, and that throw is higher at the same time after it, the
//!   engine holds the scale, and a third use reads it back (`entity.movement.gravity`).
//! - `a_gravity_set_in_a_server_block_applies_from_the_input_after_the_predicted_press`:
//!   ada's own predicted press sets her gravity in `server { }` and throws her up; her
//!   machine throws her at once and stands where the server does through the press's
//!   input tick, and the server flies her with the quarter from the next input, the
//!   boundary a game client replays from (the engine's `replay_for_movement_params`;
//!   the test's presser models no replay), higher than a throw at full gravity goes.

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, base_packs, home, player_pack, write};

const GAME: &str = "patina-r7-engine-levers";
const PACK: &str = "patina-r7-engine-levers-things";
/// The press ada's `Floater` hears, predicted.
const FLOAT: &str = "patina-r7-engine-levers:float";

/// A session in which ada stands on a floor 5 m east of the game's launcher, and
/// carries the game's `Floater`.
struct Rig {
    server: Server,
    ada: Presser,
    body: u64,
    launcher: u64,
    before: glam::Vec3,
    rate: u32,
    _tmp: tempfile::TempDir,
}

fn rig(predict: bool) -> Rig {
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
wasm = \"levers.component.wasm\"
data_format = 1

[deps]
base-player = \"^0.1\"

[permissions]
uses = [\"entity.movement\"]

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &game,
        "scripts/launcher.pta",
        "// Throws whoever uses it straight up. The second use first lowers their gravity
// to a quarter of the world's; each use keeps the gravity it read before.
component Launcher {
    sync var uses = 0
    sync var seen = 0.0
    on use(user: Entity) {
        uses += 1
        seen = user.movement.gravity ?? -1.0
        if uses == 2 {
            user.movement.gravity = 0.25
        }
        let up: Vec3 = .up
        user.motion.launch(up * 6.0)
    }
}
",
    );
    write(
        &game,
        "scripts/floater.pta",
        "// On a press of Float: the server lowers the body's gravity to a quarter, and the
// body is thrown straight up at once, on the presser's machine and on the server.
component Floater {
    sync var floats = 0
    predicted on press(@patina-r7-engine-levers:float) {
        floats += 1
        server {
            entity.movement.gravity = 0.25
        }
        let up: Vec3 = .up
        entity.motion.launch(up * 6.0)
    }
}
",
    );
    write(
        &game,
        "data/declarations/actions.ron",
        &format!(
            "// Float: a Simulation button, so a press reaches the server in the player's
// input frames and a predicted handler hears it on both machines.
[
    (
        key: \"{FLOAT}\",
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
    let base = base_packs(&["base-player"]);
    Session::open(&game, &base)
        .build()
        .unwrap_or_else(|e| panic!("the game builds against base-player: {e:#?}"));
    let players = tmp.path().join(PACK);
    let parts = [format!("{GAME}:floater"), format!("{GAME}:floater--public")];
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    player_pack(&players, PACK, &parts, true);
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
        \"{GAME}:launcher\": (),
        \"{GAME}:launcher--public\": (),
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
        .expect("the game and base-player boot");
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
                latency_ticks: if predict { 3 } else { 0 },
                predict_movement: predict,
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

    fn position(&mut self) -> glam::Vec3 {
        support::position(&mut self.server, self.body)
    }

    /// The gravity scale the engine holds for ada's body.
    fn scale(&mut self) -> f32 {
        let body = self.body;
        self.server
            .with_world(move |world| {
                let e = manifold_ecs::Entity::from_bits(body).unwrap().0;
                world
                    .hecs_ref()
                    .get::<&manifold_ecs::Tracked<manifold_player::components::MovementParams>>(e)
                    .map_or(1.0, |m| m.get().gravity_scale)
            })
            .unwrap()
    }

    /// The launcher's uses and the gravity its last use read.
    fn launcher(&mut self) -> (i64, f64) {
        let bytes = support::part(
            &mut self.server,
            self.launcher,
            &format!("{GAME}:launcher--public"),
        );
        let mut at = 0;
        let uses = support::int_at(&bytes, &mut at);
        (uses, support::f64_at(&bytes, &mut at))
    }

    /// A throw from the launcher: how high above the floor ada is a quarter second
    /// after it, and then she lands again.
    fn throw(&mut self) -> f32 {
        support::use_entity(&mut self.server, self.body, self.launcher);
        let rate = self.rate;
        self.step(rate / 4);
        let up = self.position().y - self.before.y;
        self.step(4 * rate);
        let landed = self.position();
        assert!(
            (landed.y - self.before.y).abs() < 0.3,
            "back on the floor: {} m off it",
            landed.y - self.before.y
        );
        up
    }

    fn done(mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
        self.server.shutdown().unwrap();
    }
}

#[test]
fn a_game_lowers_a_players_gravity_and_her_throw_flies_higher() {
    let mut r = rig(false);
    assert_eq!(r.scale(), 1.0, "the world's gravity to begin with");
    let full = r.throw();
    assert_eq!(r.launcher(), (1, 1.0), "the first use read the world's own");
    let light = r.throw();
    assert_eq!(r.scale(), 0.25, "the engine holds the quarter");
    assert!(
        light > full + 0.2,
        "a quarter of the gravity: {light} m up at a quarter second, against {full} m"
    );
    r.throw();
    assert_eq!(
        r.launcher(),
        (3, 0.25),
        "the third use reads the quarter back"
    );
    r.done();
}

#[test]
fn a_gravity_set_in_a_server_block_applies_from_the_input_after_the_predicted_press() {
    let mut r = rig(true);
    r.step(10);
    r.ada.predict_from_now().unwrap();
    r.step(10);
    let start = r.ada.position();
    let press = r.ada.hold(&[FLOAT]).unwrap();
    r.step(1);
    let _ = r.ada.idle();
    let rate = r.rate;
    r.step(rate);
    assert_eq!(r.scale(), 0.25, "the server set the quarter");
    // The throw is predicted at once and the two machines agree through its first
    // step. The server integrates every input after that with the quarter, the
    // boundary its change is stamped at (its first real input after the run), so an
    // owner replays
    // from exactly there (`replay_for_movement_params`, the engine's, with its own
    // test). The presser models no replay (it applies none of the server's
    // corrections), so after that step it keeps flying under the world's gravity.
    let ticks: Vec<u64> = (press.saturating_sub(2)..press + u64::from(rate / 2)).collect();
    let pairs: Vec<(u64, glam::Vec3, glam::Vec3)> = ticks
        .iter()
        .filter_map(|t| Some((*t, r.ada.predicted_at(*t)?, r.ada.server_at(*t)?)))
        .collect();
    assert!(
        pairs.len() as u32 >= rate / 3,
        "both machines' positions for the flight: {}",
        pairs.len()
    );
    for (t, p, s) in pairs.iter().filter(|(t, _, _)| *t <= press + 1) {
        assert!(
            (*p - *s).length() < 1e-4,
            "input tick {t}: the presser predicted {p:?}, the server played {s:?}"
        );
    }
    let (_, thrown, _) = pairs
        .iter()
        .find(|(t, _, _)| *t == press + 1)
        .expect("the throw's first step");
    assert!(
        thrown.y > start.y + 0.05,
        "the throw was predicted at once: {thrown:?}"
    );
    let (t, p, s) = pairs
        .iter()
        .find(|(t, _, _)| *t == press + 2)
        .expect("the step after the throw's first");
    assert!(
        s.y > p.y + 1e-3,
        "input tick {t}: the server's quarter gravity starts after the throw's first step \
         ({s:?}, against the world's {p:?})"
    );
    // Higher than a throw at 6 m/s goes under the world's gravity at that time: the
    // quarter is what the server flew her with.
    let (t, _, s) = pairs[pairs.len() - 1];
    let secs = (t - press) as f32 / rate as f32;
    let g = 9.81f32;
    let full = 6.0 * secs - 0.5 * g * secs * secs;
    assert!(
        s.y - start.y > full + 0.2,
        "at {secs} s {} m up, more than the {full} m of the world's own gravity",
        s.y - start.y
    );
    // The server block ran on the server alone and the predicted run was kept.
    let divergences = r.ada.divergences();
    assert!(divergences.is_empty(), "{divergences:#?}");
    r.done();
}
