//! Pull and Tether, base-player's motions, used across mods (proofs-d): a game's
//! launcher calls base-player's `extend Motions` shortcuts `pull` and `tether`, run as
//! base-player, which start its `Pull` and `Tether` on the user's body. The rig is
//! `base_motions.rs`'s: the launcher stands 5 m west of ada, and its use runs the
//! statements given, with `away` the way from the launcher to her (east).
//! - `a_game_pulls_a_player_through_base_players_shortcut`: pulled toward a point 4 m
//!   east at 8 m/s, she lands on it in half a second and is held there.
//! - `a_game_tethers_a_player_through_base_players_shortcut`: tied by a 1 m rope to a
//!   point 3 m above her, she stays where she is (no movement keys, her own gravity
//!   suspended while the motion runs, the rope never pulling her), with base-player's
//!   tether running.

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
    let dasher_parts = [format!("{RUSH}:dasher"), format!("{RUSH}:dasher--public")];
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
        format!("{:?}", self.active_motion())
    }

    /// The body's motion as the engine holds it, if it has one.
    fn active_motion(
        &mut self,
    ) -> Option<manifold_player::components::active_motion::ActiveMotion> {
        let body = self.body;
        self.server
            .with_world(move |world| {
                let e = manifold_ecs::Entity::from_bits(body).unwrap().0;
                world
                    .hecs_ref()
                    .get::<&manifold_ecs::Tracked<
                        manifold_player::components::active_motion::ActiveMotion,
                    >>(e)
                    .ok()
                    .map(|m| m.get().clone())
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
fn a_game_pulls_a_player_through_base_players_shortcut() {
    let mut r =
        rig("user.motion.pull(toward: user.position + away * 4.0, speed: 8m/s, until: .after(2s))");
    r.use_launcher();
    let rate = r.rate;
    r.step(rate);
    let after = r.position();
    let moved = after.x - r.before.x;
    assert!(
        (3.4..=4.6).contains(&moved),
        "pulled onto the point 4 m east: moved {moved} m, {}",
        r.story(after)
    );
    // Held there while the pull runs.
    r.step(rate / 2);
    let held = r.position();
    assert!(
        (held - after).length() < 0.3,
        "held on the point: moved on {} m, {}",
        (held - after).length(),
        r.story(held)
    );
    r.done();
}

#[test]
fn a_game_tethers_a_player_through_base_players_shortcut() {
    let mut r = rig("let up: Vec3 = .up
        user.motion.tether(anchor: user.position + up * 3.0, length: 1m, until: .after(2s))");
    r.use_launcher();
    let rate = r.rate;
    r.step(rate / 2);
    // The engine knows a motion by its kind's id, the hash of its key: base-player's
    // `Tether` is `base-player:tether`.
    let tether = manifold_player::motion::MotionKindId::of("base-player:tether");
    let motion = r.active_motion();
    let running = motion
        .as_ref()
        .filter(|m| m.end().is_none())
        .and_then(|m| m.instance());
    assert_eq!(
        running.map(|m| m.kind),
        Some(tether),
        "base-player's tether runs: {motion:?}"
    );
    let after = r.position();
    assert!(
        (after - r.before).length() < 0.3,
        "the rope holds her where she was: moved {} m, {}",
        (after - r.before).length(),
        r.story(after)
    );
    r.done();
}
