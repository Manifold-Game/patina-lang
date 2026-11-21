//! Rung 6 end to end: predicted halves. The frost staff of
//! `examples/scripts/12-frost-staff/frost_staff_predicted.pta`, as the test mod
//! `tests/mods/patina-frost` (cast with the mod's own action, its trace hitting the
//! ground, and a synced count of casts), on a player's body, in a development session
//! with a predicting client (`manifold-mod-test`'s `Presser`: a player whose machine
//! holds the mod's client instance and runs each press's predicted handlers at once,
//! while the server's answers, held back to simulate latency, keep or undo them).
//! Its `Cooldown` and `Effects` are the base library's (base-logic's, base-vitals'),
//! loaded as their packs and called across mods from predicted code (K3, E8;
//! ladder-on-base): the recharge is base's, started on the presser at once.
//!
//! - `a_cast_is_predicted_at_once_and_kept`: the press shows its count, its cooldown
//!   and its cue on the presser's machine in the same call, before the server has
//!   heard of it; the answer arrives later and agrees, so nothing is undone. Ten
//!   casts, each aimed differently, all agree.
//! - `a_cast_the_server_refuses_is_undone`: the server's cooldown is running (it
//!   started it, and the presser can't know yet), so the server's run returns early;
//!   the presser's prediction is undone: the count goes back, the cue stops, the
//!   cooldown is the server's again. The divergence names the line in
//!   `scripts/frost_staff.pta` of the first effect that differed.
//! - `a_live_edit_reaches_the_presser`: an edit to the predicted handler (a cast
//!   counts two) reloads the server's code and the presser's own client instance;
//!   the next cast predicts two at once and the server agrees.
//!
//! Costs are printed for the report.

mod support;

use std::time::{Duration, Instant};

use manifold_mod_test::{
    Client, ModTest, PlayedCue, Presser, PresserOptions, ServeOptions, Server,
};
use support::{Session, copy_sources, player_pack, reload, repo};

const MOD_ID: &str = "patina-frost";
const CAST: &str = "patina-frost:cast";
const STAFF_PUBLIC: &str = "patina-frost:frost_staff--public";
const CUE: &str = "base:frost_cast";
const COOLDOWN: &str = "patina-frost:cooldown";
/// Latency, in harness steps (ticks), each way a server message waits.
const LATENCY: u32 = 6;
/// What the caster's body carries: the staff with the parts its vars and settings
/// make, the base library's Cooldown it needs (base-logic) and Effects (base-vitals),
/// and the stats an effect acts on.
const STAFF_PARTS: [&str; 7] = [
    "patina-frost:frost_staff",
    "patina-frost:frost_staff--public",
    "patina-frost:frost_staff--settings",
    "base:cooldown",
    "base:cooldown--settings",
    "base:effects",
    "manifold-gameplay:stats",
];

/// The base packs the staff builds on and the session loads: base-logic's `Cooldown`
/// and base-vitals' `Effects`, with what they require.
fn base() -> Vec<std::path::PathBuf> {
    support::base_packs(&["base-logic", "base-vitals"])
}

/// The staff's synced count: the public part's one var, a postcard `i64`.
fn casts_of(bytes: &[u8]) -> i64 {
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
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

fn shown_casts(p: &Presser) -> i64 {
    casts_of(
        &p.shown(STAFF_PUBLIC)
            .expect("the presser's body shows its staff"),
    )
}

fn server_casts(server: &mut Server, player: u64) -> i64 {
    let bytes = server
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
                    c.get_bytes(patina_manifold::decls::type_id(STAFF_PUBLIC))
                        .map(<[u8]>::to_vec)
                })
                .unwrap_or_default()
        })
        .unwrap();
    casts_of(&bytes)
}

/// Start the presser's staff cooldown on the server only.
fn start_server_cooldown(server: &mut Server, player: u64) {
    server
        .with_world(move |world| {
            let entity = world
                .resource::<manifold_server_state::connection_set::ConnectionSet>()
                .player_entity(player)
                .expect("the player's body");
            manifold_server_state::reactions::start_cooldown(
                world,
                entity,
                manifold_gameplay::reaction::CooldownKey::of(COOLDOWN),
                0,
                1_000_000,
            );
        })
        .unwrap();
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

/// The line of the first line of `file` holding `needle`.
fn line_of(text: &str, needle: &str) -> usize {
    text.lines()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no `{needle}`"))
        + 1
}

struct Rig {
    session: Session,
    server: Server,
    presser: Presser,
    player: u64,
    _tmp: tempfile::TempDir,
}

fn rig() -> Option<Rig> {
    Some(rig_of(None))
}

/// The rig with the test mod's staff, or with `example`: the example's own predicted
/// staff written over it (cast with this mod's action), which keeps no synced state,
/// so its body lists no public part and the mod's HUD of the casts goes.
fn rig_of(example: Option<&str>) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    let mut parts: Vec<&str> = STAFF_PARTS.to_vec();
    if let Some(staff) = example {
        std::fs::write(dir.join("scripts/frost_staff.pta"), staff).unwrap();
        std::fs::remove_file(dir.join("assets/ui/hud/staff.ui.ron")).unwrap();
        std::fs::remove_file(dir.join("data/declarations/hud_layers.ron")).unwrap();
        parts.retain(|p| *p != STAFF_PUBLIC);
    }
    let deps: Vec<std::path::PathBuf> = std::iter::once(repo().join("tests/mods/base-standins"))
        .chain(base())
        .collect();
    let mut session = Session::open(&dir, &deps);
    let staff = session.file("frost_staff.pta");
    let built = session
        .save("frost_staff.pta", &staff)
        .expect("the staff compiles");
    eprintln!(
        "a full build of patina-frost took {} ms; the component is {} bytes (one module: the server half and the client half are the same code)",
        built.took.as_millis(),
        built.size
    );
    let players = tmp.path().join("patina-e2e-caster");
    player_pack(&players, "patina-e2e-caster", &parts, true);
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
                .fill_block("patina-e2e-caster:floor"),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Caster",
            PresserOptions {
                latency_ticks: LATENCY,
                ..Default::default()
            },
        )
        .expect("a predicting player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    // Look down at the floor: both machines trace the same ray to it.
    presser.look(0.0, -1.4);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    let player = presser.player_id().expect("joined");
    presser.take_cues();
    Rig {
        session,
        server,
        presser,
        player,
        _tmp: tmp,
    }
}

/// How many effects base-vitals' `Effects` applied to `entity`, on the server (the
/// engine's instances, each seen once: [`support::effects_applied`]).
fn applied(server: &mut Server, entity: u64) -> i64 {
    support::effects_applied(server, entity)
}

/// Another player, standing 5 m ahead of the caster, who then looks straight at
/// them: both machines' traces meet that body's box (as the spotter's do in
/// `grapple.rs`). The presser compares its predictions from here on. Gives the
/// other player's client and the two bodies, the caster's first.
fn a_target(server: &mut Server, presser: &mut Presser, player: u64) -> (Client, u64, u64) {
    let mut target = server.join("Target").expect("another player joins");
    server
        .step_with_pressers(&mut [&mut target], &mut [presser], 20)
        .unwrap();
    support::watch(server, presser, &mut [&mut target]);
    let me = support::body_of(server, player).expect("the caster's body");
    let them = support::body_of(server, target.player_id().unwrap()).expect("the target's body");
    let at = support::position(server, me);
    support::place(server, them, at + manifold_player::forward(0.0, 0.0) * 5.0);
    presser.look(0.0, 0.0);
    server
        .step_with_pressers(&mut [&mut target], &mut [presser], 10)
        .unwrap();
    presser.take_cues();
    (target, me, them)
}

/// Step until the presser has no reaction waiting for its answer; the steps taken
/// and every cue stopped meanwhile.
fn until_answered(server: &mut Server, presser: &mut Presser) -> (u32, Vec<u64>) {
    let (n, stopped, _) = until_answered_timed(server, presser);
    (n, stopped)
}

/// [`until_answered`], with how long each step took (the server's tick and the
/// presser reading what arrived, answers and undoing included).
fn until_answered_timed(
    server: &mut Server,
    presser: &mut Presser,
) -> (u32, Vec<u64>, Vec<Duration>) {
    let mut stopped = Vec::new();
    let mut times = Vec::new();
    for n in 1..200 {
        let started = Instant::now();
        server
            .step_with_pressers(&mut [], &mut [presser], 1)
            .unwrap();
        times.push(started.elapsed());
        stopped.extend(presser.take_cues().stopped);
        if presser.ledger_len() == 0 {
            return (n, stopped, times);
        }
    }
    panic!("no answer: {:?}", script_problems(server));
}

/// The cooldown's length (1 s) and a margin, in ticks.
const RECHARGE: u32 = 50;

#[test]
fn a_cast_is_predicted_at_once_and_kept() {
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
    // The presser compares its predictions with the server's journals from here, so
    // "nothing diverged" below is said of predictions that were compared.
    support::watch(&mut server, &mut presser, &mut []);
    assert_eq!(shown_casts(&presser), 0);
    assert!(presser.cooldown_ready(COOLDOWN));

    // The press: everything the presser's machine predicts shows in the same call,
    // before the server has the input.
    let started = Instant::now();
    let tick = presser.press(CAST).unwrap();
    let predict = started.elapsed();
    assert_eq!(
        shown_casts(&presser),
        1,
        "the count, at once (the presser's own problems: {:?})",
        presser.local_problems()
    );
    assert!(!presser.cooldown_ready(COOLDOWN), "the recharge, at once");
    let cues = presser.take_cues();
    assert_eq!(cues.keys(), [CUE], "the cue, at once");
    assert_eq!(presser.ledger_len(), 1);
    assert_eq!(
        server_casts(&mut server, player),
        0,
        "the server hasn't run it yet"
    );

    // The answer comes a round trip later and agrees: nothing is undone.
    let (steps, stopped) = until_answered(&mut server, &mut presser);
    assert!(stopped.is_empty(), "nothing undone: {stopped:?}");
    assert_eq!(
        server_casts(&mut server, player),
        1,
        "the server cast it too"
    );
    assert_eq!(shown_casts(&presser), 1);
    // A kept prediction leaves the presser's books a while after its answer (the
    // answer itself is back in 8 ticks, as the undone cast below shows): 36 ticks
    // here, and never before the round trip.
    assert!(
        (30..=40).contains(&steps),
        "a kept cast is settled 36 ticks after the press, give or take the input \
         buffer ({steps} ticks, input tick {tick})"
    );
    support::quiet(&mut presser);
    eprintln!(
        "a predicted cast showed in {} us on the presser (the press: input sent, the handler run in the client instance); the server's answer kept it {steps} ticks later",
        predict.as_micros()
    );

    // Ten more casts, each aimed elsewhere at the floor: the two machines decide the
    // same every time.
    let mut times = Vec::new();
    for k in 0..10u32 {
        server
            .step_with_pressers(&mut [], &mut [&mut presser], RECHARGE)
            .unwrap();
        presser.look(0.3 * k as f32, -1.0 - 0.05 * k as f32);
        server
            .step_with_pressers(&mut [], &mut [&mut presser], 2)
            .unwrap();
        let started = Instant::now();
        presser.press(CAST).unwrap();
        times.push(started.elapsed());
        assert_eq!(shown_casts(&presser), 2 + i64::from(k));
        assert_eq!(presser.take_cues().keys(), [CUE]);
        let (_, stopped) = until_answered(&mut server, &mut presser);
        assert!(stopped.is_empty(), "cast {k} undone");
    }
    assert_eq!(server_casts(&mut server, player), 11);
    support::quiet(&mut presser);
    assert!(
        script_problems(&mut server).is_empty(),
        "{:?}",
        script_problems(&mut server)
    );
    times.sort();
    eprintln!(
        "a predicted cast on the presser: median {} us, max {} us over 10",
        times[5].as_micros(),
        times[9].as_micros()
    );
    server.shutdown().unwrap();
}

#[test]
fn a_cast_the_server_refuses_is_undone() {
    let Some(Rig {
        session,
        mut server,
        mut presser,
        player,
        _tmp,
        ..
    }) = rig()
    else {
        return;
    };
    // A presser comparing predictions records why they differed.
    server.watch_scripts(&mut presser).unwrap();
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 20)
        .unwrap();
    assert!(presser.compares_predictions());
    presser.take_cues();

    // The server's cooldown is running (it started it), which the presser can't know
    // yet: the server's run will return at its first line.
    start_server_cooldown(&mut server, player);
    presser.press(CAST).unwrap();
    assert_eq!(shown_casts(&presser), 1, "predicted");
    let cue = presser.take_cues();
    assert_eq!(cue.keys(), [CUE]);
    let cue_id = match &cue.played[0] {
        PlayedCue::Sound { id, .. } => *id,
        other => panic!("{other:?}"),
    };

    // The answer differs: the prediction is undone, its cue stopped.
    let (steps, stopped, times) = until_answered_timed(&mut server, &mut presser);
    let undo = *times.last().unwrap();
    let mut others = times[..times.len() - 1].to_vec();
    others.sort();
    let typical = others[others.len() / 2];
    assert_eq!(stopped, vec![cue_id], "the cue stopped where it plays");
    assert_eq!(
        presser.take_undone().len(),
        1,
        "one reaction was taken back"
    );
    assert!(
        (LATENCY + 1..=LATENCY + 4).contains(&steps),
        "the answer is back a round trip after the press: {steps} ticks"
    );
    assert_eq!(shown_casts(&presser), 0, "the server's count shows again");
    assert_eq!(server_casts(&mut server, player), 0);
    assert!(
        !presser.cooldown_ready(COOLDOWN),
        "the server's cooldown reached the presser"
    );
    // Nothing lasting: a while later the presser shows exactly the server's state.
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 20)
        .unwrap();
    assert_eq!(shown_casts(&presser), 0);
    assert!(presser.take_cues().played.is_empty());

    // The divergence names the line of the first effect that differed.
    let divergences = presser.divergences();
    assert_eq!(divergences.len(), 1, "{divergences:?}");
    let d = &divergences[0];
    let src = session.file("frost_staff.pta");
    // The first effect the two runs differ in, as the engine's journal orders
    // them: the synced write of `casts` (effect 0). The recharge started a line
    // above it is not what the journal names first.
    let named = line_of(&src, "casts += 1");
    assert!(
        d.reason.contains("at effect 0")
            && d.reason
                .contains(&format!("scripts/frost_staff.pta:{named}:9 ")),
        "the divergence names the write of `casts`, at its line: {}",
        d.reason
    );
    assert!(
        d.frames
            .iter()
            .any(|f| f.at.as_ref().is_some_and(|p| p.line as usize == named)),
        "{:?}",
        d.frames
    );
    eprintln!("the divergence: {}", d.reason);
    eprintln!(
        "the undo came {steps} ticks after the press; the step that undid it took {} us, a step before it {} us (median)",
        undo.as_micros(),
        typical.as_micros()
    );
    server.shutdown().unwrap();
}

#[test]
fn a_live_edit_reaches_the_presser() {
    let Some(Rig {
        mut session,
        mut server,
        mut presser,
        player,
        _tmp,
        ..
    }) = rig()
    else {
        return;
    };
    support::watch(&mut server, &mut presser, &mut []);
    presser.press(CAST).unwrap();
    until_answered(&mut server, &mut presser);
    assert_eq!(shown_casts(&presser), 1);

    // Save: a cast counts two. The server's code watch reloads it, and the presser's
    // own client instance is swapped too.
    let staff = session.file("frost_staff.pta");
    let edited = staff.replace("casts += 1", "casts += 2");
    session
        .save("frost_staff.pta", &edited)
        .expect("it compiles");
    let swapped = reload::reloaded_on_presser(&mut server, &mut presser, &mut [], MOD_ID);
    eprintln!(
        "save to the presser's new client instance: {} ms (the watch polls twice a second)",
        swapped.as_millis()
    );
    server
        .step_with_pressers(&mut [], &mut [&mut presser], RECHARGE)
        .unwrap();
    presser.take_cues();

    // The new code predicts: two at once, and the server's new code agrees.
    presser.press(CAST).unwrap();
    assert_eq!(
        shown_casts(&presser),
        3,
        "the new code's prediction, at once"
    );
    let (_, stopped) = until_answered(&mut server, &mut presser);
    assert!(stopped.is_empty(), "the server agreed: nothing undone");
    assert_eq!(server_casts(&mut server, player), 3);
    assert_eq!(shown_casts(&presser), 3);
    support::quiet(&mut presser);
    server.shutdown().unwrap();
}

/// The one thing no test showed: a predicted cast slows another entity, on two
/// machines. The `server { }` block of the staff reaches the body the aim's trace hit
/// and the caster's own, on the server only; the caster's machine predicts the count,
/// the cue and the recharge and nothing of the block, and learns of the effects as
/// every other machine does, by replication.
#[test]
#[ignore = "engine (ladder-on-base L1): in the server's predicted run, the server block's call to base-vitals' Effects.apply on the presser's own body is answered `missing`"]
fn a_cast_slows_the_one_it_hits_on_both_machines() {
    let Rig {
        mut server,
        mut presser,
        player,
        _tmp,
        ..
    } = rig_of(None);
    let (mut target, me, them) = a_target(&mut server, &mut presser, player);
    assert_eq!(applied(&mut server, me), 0);
    assert_eq!(applied(&mut server, them), 0);

    // The press. On the caster's machine, in the same call: the count, the cue and
    // the recharge; nothing of the block. The server has not run it yet.
    presser.press(CAST).unwrap();
    assert_eq!(shown_casts(&presser), 1, "the count, at once");
    assert_eq!(presser.take_cues().keys(), [CUE], "the cue, at once");
    assert!(!presser.cooldown_ready(COOLDOWN), "the recharge, at once");
    assert_eq!(
        applied(&mut server, them),
        0,
        "the server hasn't run it yet"
    );

    // The server's run: the target slowed, the caster hastened, the cast counted.
    until_answered(&mut server, &mut presser);
    assert_eq!(
        applied(&mut server, them),
        1,
        "the target was slowed (the server's problems: {:?})",
        support::problems(&mut server)
    );
    assert_eq!(applied(&mut server, me), 1, "the caster was hastened");
    assert_eq!(server_casts(&mut server, player), 1);
    // The effects are the engine's (base-vitals' `Effects`), which tells players'
    // machines of them as it does any effect; the Effects stand-in's synced count, which
    // this test once read on both clients, is gone with it.
    server
        .step_with_pressers(&mut [&mut target], &mut [&mut presser], 2 * LATENCY + 4)
        .unwrap();

    // The control: a cast at the floor meets no entity. It is cast and counted on
    // both machines, and the block applies nothing.
    server
        .step_with_pressers(&mut [&mut target], &mut [&mut presser], RECHARGE)
        .unwrap();
    presser.look(0.0, -1.4);
    server
        .step_with_pressers(&mut [&mut target], &mut [&mut presser], 2)
        .unwrap();
    presser.take_cues();
    presser.press(CAST).unwrap();
    assert_eq!(shown_casts(&presser), 2, "the floor cast is predicted");
    until_answered(&mut server, &mut presser);
    assert_eq!(
        server_casts(&mut server, player),
        2,
        "and cast by the server"
    );
    assert_eq!(
        (applied(&mut server, them), applied(&mut server, me)),
        (1, 1),
        "nothing was hit, so nothing more was applied"
    );

    // At the target again: one more each.
    server
        .step_with_pressers(&mut [&mut target], &mut [&mut presser], RECHARGE)
        .unwrap();
    presser.look(0.0, 0.0);
    server
        .step_with_pressers(&mut [&mut target], &mut [&mut presser], 2)
        .unwrap();
    presser.press(CAST).unwrap();
    until_answered(&mut server, &mut presser);
    assert_eq!(
        (applied(&mut server, them), applied(&mut server, me)),
        (2, 2)
    );
    server
        .step_with_pressers(&mut [&mut target], &mut [&mut presser], 2 * LATENCY + 4)
        .unwrap();
    assert_eq!(server_casts(&mut server, player), 3);
    assert_eq!(shown_casts(&presser), 3);
    support::quiet(&mut presser);
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    server.shutdown().unwrap();
}

/// The example's own predicted staff, `frost_staff_predicted.pta`, run as written
/// but for its action: no synced state of its own, and a trace that meets entities
/// only. The test mod's staff differs from it (a count, a flag, a trace at
/// anything), so until here the example's shape was compiled and never run.
#[test]
#[ignore = "engine (ladder-on-base L1): in the server's predicted run, the server block's call to base-vitals' Effects.apply on the presser's own body is answered `missing`"]
fn the_examples_predicted_staff_runs_as_written() {
    let example = std::fs::read_to_string(
        repo().join("examples/scripts/12-frost-staff/frost_staff_predicted.pta"),
    )
    .unwrap();
    assert_eq!(example.matches("@game:cast").count(), 1);
    let staff = example.replace("@game:cast", "@patina-frost:cast");
    let Rig {
        mut server,
        mut presser,
        player,
        _tmp,
        ..
    } = rig_of(Some(&staff));
    let (mut target, me, them) = a_target(&mut server, &mut presser, player);
    assert!(presser.cooldown_ready(COOLDOWN));

    // Aimed at the target: the cue and the recharge at once, the effects the
    // server's.
    presser.press(CAST).unwrap();
    assert_eq!(presser.take_cues().keys(), [CUE], "the cue, at once");
    assert!(!presser.cooldown_ready(COOLDOWN), "the recharge, at once");
    assert_eq!(
        applied(&mut server, them),
        0,
        "the server hasn't run it yet"
    );
    until_answered(&mut server, &mut presser);
    assert_eq!(
        applied(&mut server, them),
        1,
        "the target was slowed (the server's problems: {:?})",
        support::problems(&mut server)
    );
    assert_eq!(applied(&mut server, me), 1, "the caster was hastened");

    // Aimed at the floor: a trace at entities meets nothing, so the handler returns
    // before the recharge and the cue, on both machines.
    server
        .step_with_pressers(&mut [&mut target], &mut [&mut presser], RECHARGE)
        .unwrap();
    presser.look(0.0, -1.4);
    server
        .step_with_pressers(&mut [&mut target], &mut [&mut presser], 2)
        .unwrap();
    presser.take_cues();
    assert!(presser.cooldown_ready(COOLDOWN), "recharged");
    presser.press(CAST).unwrap();
    assert!(presser.take_cues().played.is_empty(), "no cue");
    assert!(presser.cooldown_ready(COOLDOWN), "no recharge");
    server
        .step_with_pressers(&mut [&mut target], &mut [&mut presser], 2 * LATENCY + 6)
        .unwrap();
    assert!(
        presser.cooldown_ready(COOLDOWN),
        "the server started none either"
    );
    assert_eq!(
        (applied(&mut server, them), applied(&mut server, me)),
        (1, 1),
        "and applied nothing"
    );
    support::quiet(&mut presser);
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    server.shutdown().unwrap();
}
