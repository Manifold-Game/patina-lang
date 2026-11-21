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

mod support;

use std::time::Instant;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, reload, repo};

const MOD_ID: &str = "patina-grapple";
const GRAPPLE: &str = "patina-grapple:grapple";
const SPOT: &str = "patina-grapple:spot";
const GRAPPLE_PUBLIC: &str = "patina-grapple:grapple--public";
const SPOTTER_PUBLIC: &str = "patina-grapple:spotter--public";
const CUE: &str = "base:hook_thunk";
const COOLDOWN: &str = "patina-grapple:cooldown";
/// base-player's Pull, which the grapple starts through `motion.pull` (ladder-on-base).
const PULL: &str = "base-player:pull";
/// Latency, in harness steps (ticks), each way a server message waits.
const LATENCY: u32 = 6;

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
    Some(rig_with(&[], &[]))
}

/// The rig; `scripts` are scripts (each its file name and text) written into the
/// test's copy of the mod, and `parts` what the body carries for them.
fn rig_with(scripts: &[(&str, &str)], parts: &[&str]) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    for (name, text) in scripts {
        std::fs::write(dir.join("scripts").join(name), text).unwrap();
    }
    // The stand-ins' data, and base-logic's Cooldown and base-player's Pull with what
    // they need (ladder-on-base).
    let deps = support::standins_and_base_in(tmp.path(), &["base-logic", "base-player"]);
    let mut session = Session::open(&dir, &deps);
    let grapple = session.file("grapple.pta");
    let built = session
        .save("grapple.pta", &grapple)
        .expect("the grapple compiles");
    eprintln!(
        "a full build of patina-grapple took {} ms; the component is {} bytes",
        built.took.as_millis(),
        built.size
    );
    let players = tmp.path().join("patina-e2e-hook");
    let mut carried = vec![
        "patina-grapple:grapple",
        "patina-grapple:grapple--public",
        "patina-grapple:grapple--settings",
        "base:cooldown",
        "base:cooldown--settings",
        "patina-grapple:spotter",
        "patina-grapple:spotter--public",
    ];
    carried.extend(parts);
    player_pack(&players, "patina-e2e-hook", &carried, true);
    support::players_on_base_player(&players);
    let mut test = ModTest::at(&dir);
    for d in &deps {
        test = test.with_dev_mod(d);
    }
    let booted = test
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
    // The presser compares its predictions with the server's journals from here on,
    // so "nothing diverged" is said of predictions that were compared.
    support::watch(&mut server, &mut presser, &mut []);
    presser.take_cues();
    Rig {
        session,
        server,
        presser,
        player,
        _tmp: tmp,
    }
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
    let pairs = compare(&presser, &after);
    assert_eq!(
        pairs.len(),
        8,
        "both machines' positions for each of the eight ticks after the release"
    );
    for (t, p, s) in pairs {
        assert!(
            (p - s).length() < 1e-4,
            "after the release, input tick {t}: {p:?} {s:?}"
        );
    }
    support::quiet(&mut presser);
    assert!(
        script_problems(&mut server).is_empty(),
        "{:?}",
        script_problems(&mut server)
    );

    // The server's cost ledger counts the predicted runs (`/scripts cost`).
    let rows: Vec<(String, u64)> = server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                .entries(Some(MOD_ID))
                .iter()
                .map(|r| (r.name.to_string(), r.stats.calls))
                .collect::<Vec<_>>()
        })
        .unwrap();
    eprintln!("the server's cost rows: {rows:?}");
    let calls = |name: &str| {
        rows.iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("no cost row `{name}`: {rows:?}"))
            .1
    };
    assert_eq!(rows.len(), 2, "the press and the end: {rows:?}");
    assert_eq!(
        calls("patina-grapple::Grapple.press@patina-grapple:grapple (Predicted)"),
        1
    );
    assert_eq!(
        calls("patina-grapple::Grapple.entity.motion.ended (Predicted)"),
        1
    );
    // The step is base-player's motion's (ladder-on-base): its row is base-player's.
    let base_rows: Vec<(String, u64)> = server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                .entries(Some("base-player"))
                .iter()
                .map(|r| (r.name.to_string(), r.stats.calls))
                .collect::<Vec<_>>()
        })
        .unwrap();
    eprintln!("base-player's cost rows: {base_rows:?}");
    let steps = base_rows
        .iter()
        .find(|(n, _)| n == "base-player::Pull.step (Pure)")
        .unwrap_or_else(|| panic!("no step row: {base_rows:?}"))
        .1;
    assert!(
        (38..=42).contains(&steps),
        "a step for each of the 40 ticks it was held: {steps}"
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
    // Aimed back at them: it counts again, so the press aimed away was a press that
    // saw nobody, not a press that did nothing.
    presser.look(0.0, 0.0);
    server
        .step_with_pressers(&mut [&mut other], &mut [&mut presser], 4)
        .unwrap();
    presser.press(SPOT).unwrap();
    assert_eq!(spotter_of(&presser.shown(SPOTTER_PUBLIC).unwrap()).0, 2);
    let (_, stopped) = until_answered(&mut server, &mut presser);
    assert!(stopped.is_empty());
    assert_eq!(
        spotter_of(&server_part(&mut server, player, SPOTTER_PUBLIC)).0,
        2
    );
    support::quiet(&mut presser);
    server.shutdown().unwrap();
}

/// The grapple's own motion, for the live edit: its pull is base-player's
/// (ladder-on-base), a library the game doesn't edit, so this test's copy of the mod
/// pulls with a motion of its own (the compiler's pull fixture, renamed so it is not
/// base-player's), whose step the edit changes.
fn own_motion() -> [(String, String); 2] {
    let fixture =
        std::fs::read_to_string(repo().join("crates/patina-db/tests/fixtures/pull.pta")).unwrap();
    let own = fixture
        .replace("pub struct Pull: Motion", "pub struct OwnPull: Motion")
        .replace("start(Pull(", "start(OwnPull(")
        .replace("pub fn pull(", "pub fn own_pull(");
    assert_ne!(own, fixture);
    let grapple =
        std::fs::read_to_string(repo().join("tests/mods/patina-grapple/scripts/grapple.pta"))
            .unwrap();
    let pulling_its_own = grapple.replace("entity.motion.pull(", "entity.motion.own_pull(");
    assert_ne!(pulling_its_own, grapple);
    [
        ("own_pull.pta".to_string(), own),
        ("grapple.pta".to_string(), pulling_its_own),
    ]
}

#[test]
fn a_live_edit_to_the_motion_step_reaches_both_machines() {
    let own = own_motion();
    let scripts: Vec<(&str, &str)> = own.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let Rig {
        mut session,
        mut server,
        mut presser,
        _tmp,
        ..
    } = rig_with(&scripts, &[]);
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
    let pull = session.file("own_pull.pta");
    let edited = pull.replace(
        "return .keep(to.normal * speed)",
        "return .keep(to.normal * speed * 0.5)",
    );
    assert_ne!(pull, edited);
    session.save("own_pull.pta", &edited).expect("it compiles");
    let swapped = reload::reloaded_on_presser(&mut server, &mut presser, &mut [], MOD_ID);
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
    presser.idle();
    let (_, stopped) = until_answered(&mut server, &mut presser);
    assert!(stopped.is_empty());
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 2 * LATENCY + 4)
        .unwrap();
    let pairs = compare(&presser, &ticks);
    assert_eq!(
        pairs.len(),
        ticks.len(),
        "both machines' positions for every tick of the pull"
    );
    for (t, p, s) in pairs {
        assert!(
            (p - s).length() < 1e-4,
            "the new code on both machines, input tick {t}: {p:?} {s:?}"
        );
    }
    // The server's own motion kind runs the new step: its body moves half as far.
    let on_server = presser.server_at(ticks[3]).unwrap() - presser.server_at(ticks[2]).unwrap();
    assert!(
        (on_server.length() - full.length() / 2.0).abs() < 1e-3,
        "the new step's pull, on the server: {on_server:?} against {full:?}"
    );
    support::quiet(&mut presser);
    eprintln!(
        "save to the presser's new motion step: {} ms; a step's pull {} m before, {} m after",
        swapped.as_millis(),
        full.length(),
        half.length()
    );
    server.shutdown().unwrap();
}

/// The motion's end carries its cause: let go, a pull ends `released`, and the
/// grapple's own predicted end handler is told so on the presser's machine at once
/// and on the server. (`grapple.pta`'s handler takes no `why`, so nothing showed
/// which cause it was; here the test's copy takes it and keeps it.)
#[test]
fn the_end_handler_is_told_why() {
    let grapple =
        std::fs::read_to_string(repo().join("tests/mods/patina-grapple/scripts/grapple.pta"))
            .unwrap();
    let kept = grapple
        .replace(
            "    sync var anchor: Vec3? = none        // where the hook is stuck: everyone sees the rope\n",
            "    sync var anchor: Vec3? = none        // where the hook is stuck: everyone sees the rope\n    sync var last: MotionEnd? = none\n",
        )
        .replace(
            "    predicted on entity.motion.ended {\n        anchor = none\n",
            "    predicted on entity.motion.ended(why: MotionEnd) {\n        anchor = none\n        last = why\n",
        );
    assert_eq!(kept.matches("last").count(), 2, "both edits applied");
    let Rig {
        mut server,
        mut presser,
        player,
        _tmp,
        ..
    } = rig_with(&[("grapple.pta", &kept)], &[]);
    presser.look(0.0, -0.3);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    presser.predict_from_now().unwrap();
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    // The part is `anchor` then `last`, each an option: none and none.
    assert_eq!(presser.shown(GRAPPLE_PUBLIC).unwrap(), [0, 0]);

    hold(&mut server, &mut presser, 20);
    let held = presser.shown(GRAPPLE_PUBLIC).unwrap();
    assert_eq!(
        (held.len(), held[0], held[25]),
        (1 + 24 + 1, 1, 0),
        "held: hooked, and the motion has not ended"
    );
    presser.idle();
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 2)
        .unwrap();
    // The anchor cleared, and `last` is some(released): `released` is the second
    // case of `MotionEnd { arrived, released, … }`.
    assert_eq!(
        presser.shown(GRAPPLE_PUBLIC).unwrap(),
        [0, 1, 1],
        "the presser's machine is told `released`, before the server's answer"
    );
    assert!(presser.ledger_len() >= 1, "before the server's answer");
    until_answered(&mut server, &mut presser);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 2 * LATENCY + 4)
        .unwrap();
    assert_eq!(
        server_part(&mut server, player, GRAPPLE_PUBLIC),
        [0, 1, 1],
        "the server's handler was told `released` too"
    );
    assert_eq!(presser.shown(GRAPPLE_PUBLIC).unwrap(), [0, 1, 1]);
    support::quiet(&mut presser);
    assert!(
        script_problems(&mut server).is_empty(),
        "{:?}",
        script_problems(&mut server)
    );
    server.shutdown().unwrap();
}

/// A second component on the body that hears the motion's end.
const END_LOG: &str = "// Test-only: counts the ends of the body's motion.
component EndLog {
    sync var ends = 0

    predicted on entity.motion.ended {
        ends += 1
    }
}
";

/// "The entity's motion ended" (the prelude's words for the event): a second
/// component on the body, which did not start the motion, hears its end too.
#[test]
fn another_component_hears_the_motions_end() {
    const LOG: &str = "patina-grapple:end_log--public";
    let Rig {
        mut server,
        mut presser,
        player,
        _tmp,
        ..
    } = rig_with(
        &[("end_log.pta", END_LOG)],
        &["patina-grapple:end_log", LOG],
    );
    presser.look(0.0, -0.3);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    presser.predict_from_now().unwrap();
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    hold(&mut server, &mut presser, 20);
    presser.idle();
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 2)
        .unwrap();
    assert_eq!(
        shown_anchor(&presser),
        None,
        "the grapple's own end handler ran"
    );
    until_answered(&mut server, &mut presser);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 2 * LATENCY + 4)
        .unwrap();
    assert!(
        script_problems(&mut server).is_empty() && presser.local_problems().is_empty(),
        "nothing failed"
    );
    assert_eq!(
        (server_part(&mut server, player, LOG), presser.shown(LOG)),
        (vec![2], Some(vec![2])),
        "the other component's handler ran once on each machine"
    );
    server.shutdown().unwrap();
}

/// `server { make_noise(loudness: 24) }`: the grapple's noise is the server's alone.
/// After a press the server's world holds one noise for brains to hear, at the
/// presser's body; the presser's machine made none and failed nothing.
#[test]
fn the_grapples_noise_is_the_servers() {
    let Rig {
        mut server,
        mut presser,
        player,
        _tmp,
        ..
    } = rig_with(&[], &[]);
    presser.look(0.0, -0.3);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    // The noises brains read this tick (`CombatEvents`), as (source, loudness).
    let noises = |server: &mut Server| -> Vec<(u64, f32)> {
        server
            .read_world(|world| {
                world
                    .resource::<manifold_gameplay::world::CombatEvents>()
                    .noise
                    .iter()
                    .map(|n| (n.source.entity, n.loudness))
                    .collect()
            })
            .unwrap()
    };
    let body = support::body_of(&mut server, player).unwrap();
    let mut heard = Vec::new();
    for _ in 0..20 {
        server
            .step_with_pressers(&mut [], &mut [&mut presser], 1)
            .unwrap();
        heard.extend(noises(&mut server));
    }
    assert!(heard.is_empty(), "no noise before the press: {heard:?}");

    presser.press(GRAPPLE).unwrap();
    presser.idle();
    for _ in 0..(2 * LATENCY + 20) {
        server
            .step_with_pressers(&mut [], &mut [&mut presser], 1)
            .unwrap();
        heard.extend(noises(&mut server));
    }
    assert_eq!(
        heard,
        [(body, 24.0)],
        "one noise, the block's loudness, made by the presser's body"
    );
    assert!(
        presser.local_problems().is_empty(),
        "the presser's machine skipped the block: {:#?}",
        presser.local_problems()
    );
    assert!(
        script_problems(&mut server).is_empty(),
        "{:?}",
        script_problems(&mut server)
    );
    server.shutdown().unwrap();
}
