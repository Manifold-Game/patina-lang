//! Rung 7 end to end: structs and traits, through the grapple. The grapple of
//! `examples/scripts/08-grapple/grapple.pta`, as the test mod
//! `tests/mods/patina-grapple` (fired with the mod's own action), on a player's body,
//! in a development session with a predicting client (`manifold-mod-test`'s
//! `Presser`, here predicting its body's movement too: each input tick runs the
//! client's own predicted player loop, with the motions its timeline holds).
//!
//! The pull is a motion: `Pull`, a struct offering the prelude's `Motion` trait
//! (`scripts/pull.pta`, the base library's stand-in), started through the shortcut
//! `entity.motion.pull(...)` that an `extend Motions` adds. The engine runs
//! `Pull.step` every movement step, on the server and on the presser's machine, in
//! its compute-only mode.
//!
//! - `a_grapple_is_predicted_pulls_and_ends_in_agreement`: the press shows the
//!   anchor, the recharge and the cue on the presser's machine at once; from the
//!   next step the presser's body moves by its own prediction of the pull, and the
//!   server's body, a round trip later, stands exactly where the presser's did
//!   after each of the same input ticks. Let go, the motion ends `released` on
//!   both machines, and `predicted on entity.motion.ended` clears the anchor on
//!   the presser at once and on the server. Nothing is undone.
//! - `a_spotters_entity_trace_agrees_on_both_machines`: a predicted trace at
//!   `.entities` meets another player's body box on the presser's machine and on
//!   the server alike (one set of volumes), and misses alike when aimed away.
//! - `a_live_edit_to_the_motion_step_reaches_both_machines`: an edit to
//!   `Pull.step` (half the speed) reloads the server's motion kind and the
//!   presser's own; the next pull moves half as far a step on both machines, and
//!   they still agree.
//!
//! Costs (a step's guest call, the build, the component's size) are printed for
//! the report.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use patina_db::Db;
use patina_host::HostBundle;
use patina_manifold::Backend;
use patina_manifold::package::{ShapeLedger, write_atomic};
use patina_syntax::LineIndex;

const MOD_ID: &str = "patina-grapple";
const SCRIPTS: [&str; 4] = ["grapple.pta", "pull.pta", "cooldown.pta", "spotter.pta"];
const GRAPPLE: &str = "patina-grapple:grapple";
const SPOT: &str = "patina-grapple:spot";
const GRAPPLE_PUBLIC: &str = "patina-grapple:grapple--public";
const SPOTTER_PUBLIC: &str = "patina-grapple:spotter--public";
const CUE: &str = "base:hook_thunk";
const COOLDOWN: &str = "patina-grapple:cooldown";
const PULL: &str = "patina-grapple:pull";
/// Latency, in harness steps (ticks), each way a server message waits.
const LATENCY: u32 = 6;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        let name = e.file_name();
        let s = name.to_string_lossy();
        if s.ends_with(".component.wasm") || s == "contract.toml" || s == ".patina" {
            continue;
        }
        if p.is_dir() {
            copy_dir(&p, &to.join(&name));
        } else {
            std::fs::copy(&p, to.join(&name)).unwrap();
        }
    }
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// A data pack for the test's players: a body carrying the grapple, the Cooldown it
/// needs and the spotter, and a floor to stand on and grapple to.
fn player_pack(dir: &Path) {
    write(
        dir,
        "mod.toml",
        "[package]
id = \"patina-e2e-hook\"
name = \"patina-e2e-hook\"
display_name = \"Patina e2e hook\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"data-pack\"
data_format = 1

[assets]
dir = \"assets\"
",
    );
    write(
        dir,
        "data/player/designate.ron",
        "(archetype: \"patina-e2e-hook:body\")\n",
    );
    write(
        dir,
        "data/archetypes/body.ron",
        r#"Archetype(id: "patina-e2e-hook:body", persistence: External,
    components: {
        "manifold-sim:position": (), "manifold-sim:velocity": (), "manifold-sim:yaw": (),
        "manifold-sim:pitch": (), "manifold-sim:motion-mode": (), "manifold-sim:display-name": (),
        "manifold-sim:camera": (eye_offset: (x: 0.0, y: 1.6, z: 0.0), fov_radians: 1.5707964),
        "manifold-sim:body-ref": (body: "patina-e2e-hook:frame"),
        "patina-grapple:grapple": (),
        "patina-grapple:grapple--public": (),
        "patina-grapple:grapple--settings": (),
        "patina-grapple:cooldown": (),
        "patina-grapple:cooldown--settings": (),
        "patina-grapple:spotter": (),
        "patina-grapple:spotter--public": (),
    })
"#,
    );
    write(
        dir,
        "data/player_bodies/frame.ron",
        r#"PlayerBody(id: "patina-e2e-hook:frame", half_width: 0.3, height: 1.8, step_height: 0.5,
    jump_velocity: 6.0, terminal_velocity: 30.0, gravity_scale: 1.0, reference_speed: 4.0,
    sprint_mul: 1.0, sneak_mul: 1.0, fly_speed: 8.0, fly_vertical_speed: 6.0, fly_sprint_mul: 1.0,
    climb_speed: 0.0, max_drop: 3.0, debug_speed_mul: 1.0, carry_decay_ground: 12.0,
    carry_decay_air: 0.5, carry_max: 40.0, mass_kg: 75.0, impact: (landing: 10.0, wall: 10.0, struck: 4.0),
    footstep: (stride: 1.8, land_min_drop: 0.5), sneak_eye_factor: 1.0, sneak_eye_lerp_ms: 150,
    held_light_height: 1.2,
    controls: (jump: None, sneak: None, sprint: None, toggle_flight: None, debug_speed: None))
"#,
    );
    write(
        dir,
        "assets/blocks/floor.ron",
        r#"Block(name: "patina-e2e-hook:floor", is_solid: true, render_pass: Opaque,
    textures: All("patina-e2e-hook:block/floor"))
"#,
    );
    write(
        dir,
        "data/declarations/blocks.ron",
        "[\"blocks/floor.ron\"]\n",
    );
}

/// The mod folder and a compiler session over it, as `patina watch` holds one.
struct Session {
    dir: PathBuf,
    db: Db,
    ledger: ShapeLedger,
}

impl Session {
    fn new(dir: PathBuf) -> Self {
        let bundle =
            HostBundle::read_manifold_checkout(&repo().join("engine")).expect("the host bundle");
        let backend = Arc::new(Backend::new(bundle).expect("the backend"));
        let mut db = Db::new(backend);
        let mut assets = patina_sema::Assets::default();
        for root in [dir.clone(), repo().join("tests/mods/base-standins")] {
            for (rel, text) in data_files(&root) {
                patina_manifold::assets::add_data_file(&mut assets, &rel, &text);
            }
        }
        patina_manifold::assets::finish(&mut assets);
        db.set_assets(assets);
        Session {
            dir,
            db,
            ledger: ShapeLedger::default(),
        }
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join("scripts").join(name)).unwrap()
    }

    /// Save `src` as `scripts/<name>` and compile the mod: the package is written only
    /// when it compiles. Gives the build's time and the component's size.
    fn save(&mut self, name: &str, src: &str) -> Result<(Duration, usize), Vec<String>> {
        std::fs::write(self.dir.join("scripts").join(name), src).unwrap();
        let started = Instant::now();
        for f in SCRIPTS {
            let text = std::fs::read_to_string(self.dir.join("scripts").join(f)).unwrap();
            self.db.set_file(&format!("scripts/{f}"), text);
        }
        let build = self.db.build(MOD_ID, &self.ledger);
        let took = started.elapsed();
        let Some(linked) = build.linked else {
            return Err(build
                .diagnostics
                .iter()
                .filter(|d| d.is_error())
                .map(|d| {
                    let text = self.db.file(&d.file).unwrap_or_default();
                    let at = LineIndex::new(text).line_col(d.range.start);
                    format!("{}:{}:{} {} {}", d.file, at.line, at.col, d.code, d.message)
                })
                .collect());
        };
        self.ledger = build.ledger;
        write_atomic(
            &self.dir.join("contract.toml"),
            linked.contract_toml.as_bytes(),
        )
        .unwrap();
        write_atomic(
            &self.dir.join("patina_grapple.component.wasm"),
            &linked.component,
        )
        .unwrap();
        Ok((took, linked.component.len()))
    }
}

/// Every `data/` file under a mod folder, by path relative to it.
fn data_files(root: &Path) -> Vec<(String, String)> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else if p.extension().is_some_and(|x| x == "ron") {
                let rel = p
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, std::fs::read_to_string(&p).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(&root.join("data"), root, &mut out);
    out
}

/// The grapple's synced anchor: the public part's one var, a postcard
/// `Option<{ x, y, z }>` of `f64`s.
fn anchor_of(bytes: &[u8]) -> Option<[f64; 3]> {
    if bytes.first().copied().unwrap_or(0) == 0 {
        return None;
    }
    let f = |k: usize| f64::from_le_bytes(bytes[1 + 8 * k..9 + 8 * k].try_into().unwrap());
    Some([f(0), f(1), f(2)])
}

fn shown_anchor(p: &Presser) -> Option<[f64; 3]> {
    anchor_of(&p.shown(GRAPPLE_PUBLIC).expect("the body shows its grapple"))
}

fn server_part(server: &mut Server, player: u64, key: &'static str) -> Vec<u8> {
    server
        .with_world(move |world| {
            let entity = world
                .resource::<manifold_server_state::connection_set::ConnectionSet>()
                .player_entity(player)
                .expect("the player's body");
            world
                .hecs_ref()
                .get::<&manifold_engine::DynComponents>(entity)
                .ok()
                .and_then(|c| {
                    c.get_bytes(patina_manifold::decls::type_id(key))
                        .map(<[u8]>::to_vec)
                })
                .unwrap_or_default()
        })
        .unwrap()
}

/// The spotter's count and its last distance: a zigzag varint, then an `f64`.
fn spotter_of(bytes: &[u8]) -> (i64, f64) {
    let (mut v, mut shift, mut at) = (0u64, 0, 0);
    loop {
        let x = bytes[at];
        at += 1;
        v |= u64::from(x & 0x7f) << shift;
        shift += 7;
        if x & 0x80 == 0 {
            break;
        }
    }
    let n = ((v >> 1) as i64) ^ -((v & 1) as i64);
    (n, f64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()))
}

fn script_problems(server: &mut Server) -> Vec<String> {
    server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptFeedLog>()
                .problems()
                .map(|p| p.notice())
                .collect()
        })
        .unwrap()
}

struct Rig {
    session: Session,
    server: Server,
    presser: Presser,
    player: u64,
    _tmp: tempfile::TempDir,
}

fn rig() -> Option<Rig> {
    if !repo().join("engine/crates/manifold-mod-test").exists() {
        eprintln!("no engine linked at engine/; skipped");
        return None;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_dir(&repo().join("tests/mods/patina-grapple"), &dir);
    let mut session = Session::new(dir.clone());
    let grapple = session.file("grapple.pta");
    let (took, size) = session
        .save("grapple.pta", &grapple)
        .expect("the grapple compiles");
    eprintln!(
        "a full build of patina-grapple took {} ms; the component is {size} bytes",
        took.as_millis()
    );
    let players = tmp.path().join("patina-e2e-hook");
    player_pack(&players);
    let booted = ModTest::at(&dir)
        .with_dev_mod(repo().join("tests/mods/base-standins"))
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block("patina-e2e-hook:floor"),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Hooker",
            PresserOptions {
                latency_ticks: LATENCY,
                predict_movement: true,
            },
        )
        .expect("a predicting player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    let player = presser.player_id().expect("joined");
    presser.take_cues();
    Some(Rig {
        session,
        server,
        presser,
        player,
        _tmp: tmp,
    })
}

/// Hold the grapple for `ticks` input ticks (the first one presses it); each
/// tick's input tick.
fn hold(server: &mut Server, presser: &mut Presser, ticks: u32) -> Vec<u64> {
    let mut sent = Vec::new();
    for _ in 0..ticks {
        sent.push(presser.hold(&[GRAPPLE]).unwrap());
        server
            .step_with_pressers(&mut [], &mut [presser], 1)
            .unwrap();
    }
    sent
}

/// Step until the presser has no reaction waiting for its answer.
fn until_answered(server: &mut Server, presser: &mut Presser) -> (u32, Vec<u64>) {
    let mut stopped = Vec::new();
    for n in 1..300 {
        server
            .step_with_pressers(&mut [], &mut [presser], 1)
            .unwrap();
        stopped.extend(presser.take_cues().stopped);
        if presser.ledger_len() == 0 {
            return (n, stopped);
        }
    }
    panic!("no answer: {:?}", script_problems(server));
}

/// Both machines' feet after each of `ticks`: the presser's prediction and the
/// server's, once the server has played them.
fn compare(presser: &Presser, ticks: &[u64]) -> Vec<(u64, glam::Vec3, glam::Vec3)> {
    ticks
        .iter()
        .filter_map(|t| Some((*t, presser.predicted_at(*t)?, presser.server_at(*t)?)))
        .collect()
}

#[test]
fn a_grapple_is_predicted_pulls_and_ends_in_agreement() {
    let Some(Rig {
        mut server,
        mut presser,
        player,
        _tmp,
        ..
    }) = rig()
    else {
        return;
    };
    // Look ahead and down at the floor, some metres off, and predict from here.
    presser.look(0.0, -0.3);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    presser.predict_from_now().unwrap();
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    presser.take_cues();
    assert_eq!(shown_anchor(&presser), None);
    let start = presser.position();

    // The press: the anchor, the recharge and the cue show in the same call.
    let started = Instant::now();
    let press = presser.hold(&[GRAPPLE]).unwrap();
    let predict = started.elapsed();
    let anchor = shown_anchor(&presser).expect("the anchor, at once");
    assert!(!presser.cooldown_ready(COOLDOWN), "the recharge, at once");
    assert_eq!(presser.take_cues().keys(), [CUE], "the cue, at once");
    assert_eq!(
        anchor_of(&server_part(&mut server, player, GRAPPLE_PUBLIC)),
        None,
        "the server hasn't run it yet"
    );
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 1)
        .unwrap();
    // Held: the body is pulled on this machine from the next step, with no answer
    // from the server yet.
    let mut ticks = vec![press];
    ticks.extend(hold(&mut server, &mut presser, 40));
    let moved = presser.position() - start;
    let to_anchor = glam::Vec3::new(anchor[0] as f32, anchor[1] as f32, anchor[2] as f32) - start;
    assert!(
        moved.length() > 0.5 * to_anchor.length(),
        "pulled toward the anchor on the presser: moved {moved:?} of {to_anchor:?}"
    );
    // The server played the same input ticks a round trip later: after each, its
    // body stood where the presser's prediction did.
    let pairs = compare(&presser, &ticks);
    assert!(
        pairs.len() > 20,
        "the server's positions arrived: {}",
        pairs.len()
    );
    let worst = pairs
        .iter()
        .map(|(_, p, s)| (*p - *s).length())
        .fold(0.0f32, f32::max);
    for (t, p, s) in &pairs {
        assert!(
            (*p - *s).length() < 1e-4,
            "input tick {t}: the presser predicted {p:?}, the server played {s:?}"
        );
    }
    let first_move = pairs
        .iter()
        .find(|(_, p, _)| (*p - start).length() > 1e-3)
        .map(|(t, _, _)| *t);
    eprintln!(
        "a grapple predicted in {} us; the body moved from input tick {:?} (the press {press}); {} input ticks compared on both machines, the largest difference {worst} m",
        predict.as_micros(),
        first_move,
        pairs.len()
    );
    assert_eq!(
        first_move,
        Some(press + 1),
        "the pull runs from the step after the press"
    );
    assert_eq!(
        anchor_of(&server_part(&mut server, player, GRAPPLE_PUBLIC)).map(|a| a.map(|x| x as f32)),
        Some(anchor.map(|x| x as f32)),
        "the server hooked the same point"
    );

    // Let go: the motion ends `released` on both machines, and the chained
    // `predicted on entity.motion.ended` clears the anchor on the presser at once.
    // The release's step ends the motion here; the chained handler runs on the
    // next input tick, a round trip before the server's answer.
    let release = presser.idle();
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 2)
        .unwrap();
    assert_eq!(shown_anchor(&presser), None, "the anchor, cleared at once");
    assert!(
        presser.ledger_len() >= 1,
        "cleared before the server's answer to it"
    );
    let (_, stopped) = until_answered(&mut server, &mut presser);
    assert!(stopped.is_empty(), "nothing undone: {stopped:?}");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 2 * LATENCY + 10)
        .unwrap();
    assert_eq!(
        anchor_of(&server_part(&mut server, player, GRAPPLE_PUBLIC)),
        None,
        "the server cleared it too"
    );
    assert_eq!(shown_anchor(&presser), None);
    // After the release the body falls or stands as both machines agree.
    let after: Vec<u64> = (release..release + 8).collect();
    for (t, p, s) in compare(&presser, &after) {
        assert!(
            (p - s).length() < 1e-4,
            "after the release, input tick {t}: {p:?} {s:?}"
        );
    }
    assert!(
        presser.divergences().is_empty() && presser.local_problems().is_empty(),
        "{:?} {:?}",
        presser.divergences(),
        presser.local_problems()
    );
    assert!(
        script_problems(&mut server).is_empty(),
        "{:?}",
        script_problems(&mut server)
    );

    // The server's cost ledger counts the predicted runs (`/scripts cost`).
    let rows = server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                .entries(Some(MOD_ID))
                .iter()
                .map(|r| format!("{r:?}"))
                .collect::<Vec<_>>()
        })
        .unwrap();
    eprintln!("the server's cost rows: {rows:?}");
    assert!(
        rows.iter().any(|r| r.contains("Grapple.press")),
        "the predicted press is counted: {rows:?}"
    );
    // What one step costs: the server's guest motion kind called as the movement
    // code calls it (the guest call through the mod's instance, its decode and
    // answer), timed over many calls.
    let (calls, per) = server
        .with_world(|world| {
            let kinds = world.resource::<manifold_player::motion::MotionKinds>();
            let id = manifold_player::motion::MotionKindId::of(PULL);
            let kind = kinds.get(id).expect("the pull is a motion kind");
            let mut params = Vec::new();
            for x in [3.0f64, 2.0, 1.0, 18.0] {
                params.extend_from_slice(&x.to_le_bytes());
            }
            let body = manifold_player::motion::BodyState {
                position: glam::Vec3::ZERO,
                velocity: glam::Vec3::ZERO,
                on_ground: true,
                flying: false,
                yaw: 0.0,
                pitch: 0.0,
            };
            let input = manifold_player::motion::StepInput {
                elapsed: 3,
                dt: 0.025,
                gravity: 9.81,
                move_axes: [0.0; 3],
                jump: false,
                sprint: false,
                sneak: false,
            };
            let n = 2000u32;
            let started = Instant::now();
            let mut last = None;
            for _ in 0..n {
                last = Some(kind.step(&params, &body, &input));
            }
            eprintln!("the last step answered {last:?}");
            (n, started.elapsed() / n)
        })
        .unwrap();
    eprintln!(
        "a guest motion step (Pull.step through the server's instance): {} ns a call over {calls}",
        per.as_nanos()
    );
    server.shutdown().unwrap();
}

#[test]
fn a_spotters_entity_trace_agrees_on_both_machines() {
    let Some(Rig {
        mut server,
        mut presser,
        player,
        _tmp,
        ..
    }) = rig()
    else {
        return;
    };
    // Another player, standing 5 m ahead of the presser.
    let mut other = server.join("Target").expect("another player");
    server
        .step_with_pressers(&mut [&mut other], &mut [&mut presser], 20)
        .unwrap();
    let target = other.player_id().expect("joined");
    let ahead = manifold_player::forward(0.0, 0.0) * 5.0;
    server
        .with_world(move |world| {
            let set = world.resource::<manifold_server_state::connection_set::ConnectionSet>();
            let me = set.player_entity(player).unwrap();
            let them = set.player_entity(target).unwrap();
            let at = world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<manifold_player::components::Position>>(me)
                .unwrap()
                .get()
                .0;
            let mut p = world
                .hecs_ref()
                .get::<&mut manifold_ecs::Tracked<manifold_player::components::Position>>(them)
                .unwrap();
            let tick = p.changed_tick();
            *p.get_mut(tick + 1) = manifold_player::components::Position(at + ahead);
        })
        .unwrap();
    presser.look(0.0, 0.0);
    server
        .step_with_pressers(&mut [&mut other], &mut [&mut presser], 10)
        .unwrap();

    // Aimed at them: the presser's trace meets their body box at once, as the
    // server's does for the same press.
    presser.press(SPOT).unwrap();
    let (n, d) = spotter_of(&presser.shown(SPOTTER_PUBLIC).unwrap());
    assert_eq!(n, 1, "the presser saw them at once");
    assert!((4.0..5.0).contains(&d), "at the box's face: {d}");
    let (_, stopped) = until_answered(&mut server, &mut presser);
    assert!(stopped.is_empty());
    let (sn, sd) = spotter_of(&server_part(&mut server, player, SPOTTER_PUBLIC));
    assert_eq!(sn, 1, "the server saw them too");
    assert!(
        (sd - d).abs() < 1e-4,
        "the same distance on both machines: {d} and {sd}"
    );
    eprintln!("both machines' entity trace met the other player's box at {d} m");

    // Aimed away: neither machine sees anyone, and nothing is undone.
    presser.look(std::f32::consts::PI, 0.0);
    server
        .step_with_pressers(&mut [&mut other], &mut [&mut presser], 4)
        .unwrap();
    presser.press(SPOT).unwrap();
    assert_eq!(spotter_of(&presser.shown(SPOTTER_PUBLIC).unwrap()).0, 1);
    let (_, stopped) = until_answered(&mut server, &mut presser);
    assert!(stopped.is_empty());
    assert_eq!(
        spotter_of(&server_part(&mut server, player, SPOTTER_PUBLIC)).0,
        1
    );
    assert!(presser.divergences().is_empty() && presser.local_problems().is_empty());
    server.shutdown().unwrap();
}

#[test]
fn a_live_edit_to_the_motion_step_reaches_both_machines() {
    let Some(Rig {
        mut session,
        mut server,
        mut presser,
        _tmp,
        ..
    }) = rig()
    else {
        return;
    };
    server.watch_scripts(&mut presser).unwrap();
    presser.look(0.0, -0.25);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    presser.predict_from_now().unwrap();
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    // One pull at full speed: how far a step goes.
    let ticks = hold(&mut server, &mut presser, 8);
    let full = presser.predicted_at(ticks[3]).unwrap() - presser.predicted_at(ticks[2]).unwrap();
    presser.idle();
    until_answered(&mut server, &mut presser);

    // Save: the pull at half its speed. The server's motion kind and the presser's
    // own instance reload.
    let pull = session.file("pull.pta");
    let edited = pull.replace(
        "return .keep(to.normal * speed)",
        "return .keep(to.normal * speed * 0.5)",
    );
    assert_ne!(pull, edited);
    let saved = Instant::now();
    session.save("pull.pta", &edited).expect("it compiles");
    let mut swapped = None;
    for _ in 0..2000 {
        server
            .step_with_pressers(&mut [], &mut [&mut presser], 1)
            .unwrap();
        if let Some((_, outcome)) = presser.code_reloads().first() {
            assert!(
                outcome.is_ok(),
                "the presser's instance swapped: {outcome:?}"
            );
            swapped = Some(saved.elapsed());
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let swapped = swapped.expect("the presser's code reloaded");
    // The recharge, and turn back toward open floor.
    presser.look(3.0, -0.25);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();

    let ticks = hold(&mut server, &mut presser, 20);
    let half = presser.predicted_at(ticks[3]).unwrap() - presser.predicted_at(ticks[2]).unwrap();
    assert!(
        (half.length() - full.length() / 2.0).abs() < 1e-3,
        "the new step's pull, on the presser: {half:?} against {full:?}"
    );
    for (t, p, s) in compare(&presser, &ticks) {
        assert!(
            (p - s).length() < 1e-4,
            "the new code on both machines, input tick {t}: {p:?} {s:?}"
        );
    }
    presser.idle();
    let (_, stopped) = until_answered(&mut server, &mut presser);
    assert!(stopped.is_empty());
    assert!(presser.divergences().is_empty() && presser.local_problems().is_empty());
    eprintln!(
        "save to the presser's new motion step: {} ms; a step's pull {} m before, {} m after",
        swapped.as_millis(),
        full.length(),
        half.length()
    );
    server.shutdown().unwrap();
}
