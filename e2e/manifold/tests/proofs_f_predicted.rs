//! Decided rules of predicted code only two machines show (decision-proofs, unit
//! r6/proofs-2), on the test mod `tests/mods/patina-proofs-g`: each component on the
//! body of a predicting client (`manifold-mod-test`'s `Presser`, its server's answers
//! held back six ticks), as `probes_predicted.rs` puts them.
//!
//! - `at_most_32_predicted_handlers_run_for_one_press`: 33 components hear one
//!   press; 32 run, on both machines alike.
//! - `a_server_blocks_work_spends_the_runs_own_fuel_on_the_server`: a block counts a
//!   million on the server, past the run's fuel: the server's run runs out, and the
//!   presser's machine, which skipped the block, takes the server's answer.
//! - `a_predicted_part_runs_out_of_fuel_on_both_machines`: the same count in the
//!   predicted part runs out on the presser's machine and on the server alike, which
//!   grants the run the same fuel (the owner's decision, 2026-12-05).
//! - `a_predicted_cooldown_start_past_32_fails_on_both_machines`: 32 cooldowns start;
//!   a 33rd start fails the run on both machines, nothing it wrote kept on either.
//! - `a_cooldown_server_code_starts_is_predicted_against`: the server's own timer
//!   starts a cooldown; the player's machine learns of it and predicts against it.
//! - `on_frame_is_held_to_its_fuel_per_frame`: a frame system counting past the
//!   frame's fuel, frame after frame, is switched off on its 60th frame over; the
//!   machine's frames go on.

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, copy_sources, ints, player_pack};

const MOD_ID: &str = "patina-proofs-g";
const PACK: &str = "patina-e2e-proofs-g";
/// Latency, in harness steps (ticks), each way a server message waits.
const LATENCY: u32 = 6;
/// A frame's length, in seconds.
const DT: f32 = 1.0 / 60.0;

struct Rig {
    server: Server,
    presser: Presser,
    /// The presser's body.
    me: u64,
    _tmp: tempfile::TempDir,
}

/// The mod built by the driver, a floor, and a predicting player whose body carries
/// the components `names` (each its marker part and its synced part).
fn rig(names: &[&str]) -> Rig {
    let parts: Vec<String> = names
        .iter()
        .flat_map(|n| [format!("{MOD_ID}:{n}"), format!("{MOD_ID}:{n}--public")])
        .collect();
    rig_parts(&parts)
}

/// [`rig`], the body carrying the parts `parts`.
fn rig_parts(parts: &[String]) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    Session::open(&dir, &[])
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let players = tmp.path().join(PACK);
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    player_pack(&players, PACK, &parts, true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Presser",
            PresserOptions {
                latency_ticks: LATENCY,
                ..Default::default()
            },
        )
        .expect("a predicting player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    presser.look(0.0, -1.4);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    let me = support::body_of(&mut server, presser.player_id().unwrap()).expect("its body");
    presser.take_cues();
    Rig {
        server,
        presser,
        me,
        _tmp: tmp,
    }
}

/// The ints of component `name`'s synced part on the presser's body as its own
/// machine shows them.
fn shown(presser: &Presser, name: &str) -> Vec<i64> {
    let key = format!("{MOD_ID}:{name}--public");
    ints(
        &support::presser_part(presser, &key)
            .unwrap_or_else(|| panic!("the presser's machine holds no `{key}`")),
    )
}

/// The ints of component `name`'s synced part on `entity` on the server.
fn held(server: &mut Server, entity: u64, name: &str) -> Vec<i64> {
    ints(&support::part(
        server,
        entity,
        &format!("{MOD_ID}:{name}--public"),
    ))
}

/// The 33 components of `many.pta`, each one handler of the same press.
const ANIMALS: [&str; 33] = [
    "ant", "bee", "cat", "dog", "eel", "fox", "gnu", "hen", "ibis", "jay", "kiwi", "lark", "mole",
    "newt", "owl", "pig", "quail", "rat", "seal", "toad", "urchin", "vole", "wasp", "yak", "zebu",
    "asp", "bat", "cod", "doe", "elk", "frog", "gull", "hare",
];

/// At most 32 predicted handlers run for one input tick of one player, and the rest
/// are run on neither machine [P2].
#[test]
fn at_most_32_predicted_handlers_run_for_one_press() {
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig(&ANIMALS);
    support::watch(&mut server, &mut presser, &mut []);
    presser.press("patina-proofs-g:many").unwrap();
    let mine: Vec<i64> = ANIMALS.iter().map(|a| shown(&presser, a)[0]).collect();
    assert_eq!(
        mine.iter().sum::<i64>(),
        32,
        "32 ran on the presser's machine, at once: {mine:?}"
    );
    support::until_answered(&mut server, &mut presser, &mut []);
    let theirs: Vec<i64> = ANIMALS
        .iter()
        .map(|a| held(&mut server, me, a)[0])
        .collect();
    assert_eq!(theirs, mine, "the same 32 on the server");
    support::quiet(&mut presser);
    assert!(support::notices(&mut server).is_empty());
    server.shutdown().unwrap();
}

/// A predicted run has one grant of fuel on both machines, and on the server its
/// `server { }` blocks spend from it too: neither executor can refill a guest's fuel
/// inside an import, and the server gives no allowance on top (the owner's decision,
/// 2026-12-05; until then it added a block's allowance, and the run kept). A block that
/// counts a million runs the server's run out: the presser's machine, which skipped
/// the block, showed its cast at once and takes the server's answer, undoing it.
#[test]
fn a_server_blocks_work_spends_the_runs_own_fuel_on_the_server() {
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig(&["burner"]);
    support::watch(&mut server, &mut presser, &mut []);
    presser.press("patina-proofs-g:burn").unwrap();
    assert_eq!(shown(&presser, "burner"), [1], "the cast, at once");
    support::until_answered(&mut server, &mut presser, &mut []);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 2 * LATENCY + 4)
        .unwrap();
    assert_eq!(
        held(&mut server, me, "burner"),
        [0],
        "the server's run ran out"
    );
    assert_eq!(
        ints(&support::part(&mut server, me, &format!("{MOD_ID}:burner"))),
        [0],
        "and its block's count is not kept"
    );
    let undone = presser.take_undone();
    eprintln!("undone {undone:?}");
    assert!(!undone.is_empty(), "the presser's cast is undone");
    assert_eq!(
        shown(&presser, "burner"),
        [0],
        "and the server's answer shown"
    );
    let notices = support::notices(&mut server);
    eprintln!("{notices:#?}");
    assert!(
        notices.iter().any(|n| n.contains("fuel")),
        "the server says its run ran out of fuel: {notices:#?}"
    );
    server.shutdown().unwrap();
}

/// A predicted part that runs out of fuel on the presser's machine runs out on the
/// server too: both machines give the run the same fuel, so both fail it alike and
/// nothing that run did shows on either (the owner's decision, 2026-12-05; until then
/// the server's grant held a block's allowance too, and it kept the run the presser's
/// machine had failed).
#[test]
fn a_predicted_part_runs_out_of_fuel_on_both_machines() {
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig(&["spinner"]);
    support::watch(&mut server, &mut presser, &mut []);
    presser.press("patina-proofs-g:spin").unwrap();
    assert_eq!(
        shown(&presser, "spinner"),
        [0, 0],
        "the presser's run ran out: nothing shown"
    );
    let local = presser.local_problems();
    eprintln!("presser {local:#?}");
    assert!(
        local.iter().any(|p| p.reason.contains("fuel")),
        "the presser's own run ran out of fuel: {local:#?}"
    );
    support::until_answered(&mut server, &mut presser, &mut []);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 2 * LATENCY + 4)
        .unwrap();
    assert_eq!(
        held(&mut server, me, "spinner"),
        [0, 0],
        "the server's run ran out at the same grant"
    );
    assert_eq!(shown(&presser, "spinner"), [0, 0]);
    let notices = support::notices(&mut server);
    eprintln!("{notices:#?}");
    assert!(
        notices.iter().any(|n| n.contains("fuel")),
        "the server says its run ran out of fuel: {notices:#?}"
    );
    assert!(
        presser.divergences().is_empty(),
        "both machines failed it alike: {:#?}",
        presser.divergences()
    );
    server.shutdown().unwrap();
}

/// One mod holds at most 32 running cooldowns on one entity; a predicted start past
/// that fails the run on both machines [second engine wave, 2026-11-14]. The server
/// checks it before the run's writes, so the 33rd's `more += 1` is kept on neither
/// (until r7/predicted it checked after them, and kept the server's).
#[test]
fn a_predicted_cooldown_start_past_32_fails_on_both_machines() {
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig(&["stacker"]);
    support::watch(&mut server, &mut presser, &mut []);
    presser.press("patina-proofs-g:stack").unwrap();
    assert_eq!(shown(&presser, "stacker"), [1, 0], "32 started, at once");
    support::until_answered(&mut server, &mut presser, &mut []);
    assert_eq!(held(&mut server, me, "stacker"), [1, 0]);
    support::quiet(&mut presser);
    assert!(!presser.cooldown_ready("s31"), "the 32nd runs");

    presser.press("patina-proofs-g:one_more").unwrap();
    assert_eq!(
        shown(&presser, "stacker"),
        [1, 0],
        "a 33rd start fails the presser's run"
    );
    assert!(
        !presser.local_problems().is_empty(),
        "the presser's run failed"
    );
    support::until_answered(&mut server, &mut presser, &mut []);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 2 * LATENCY + 4)
        .unwrap();
    assert_eq!(held(&mut server, me, "stacker"), [1, 0], "and the server's");
    assert!(presser.cooldown_ready("t"), "the 33rd never started");
    let notices = support::notices(&mut server);
    eprintln!("{notices:#?}");
    assert!(!notices.is_empty(), "the server says its run failed");
    assert!(
        presser.divergences().is_empty(),
        "{:#?}",
        presser.divergences()
    );
    server.shutdown().unwrap();
}

/// A cooldown server code starts is the engine cooldown predicted code reads: once it
/// reaches the player's machine, a press predicts against it, and both machines agree
/// [decided under the owner's delegation, 2026-11-11].
#[test]
fn a_cooldown_server_code_starts_is_predicted_against() {
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig(&["gate"]);
    support::watch(&mut server, &mut presser, &mut []);
    assert!(presser.cooldown_ready("gate"), "not started yet");
    presser.press("patina-proofs-g:pass").unwrap();
    assert_eq!(shown(&presser, "gate"), [1], "it passes, at once");
    support::until_answered(&mut server, &mut presser, &mut []);
    assert_eq!(held(&mut server, me, "gate"), [1]);
    // The server's timer starts it six seconds in.
    let rate = support::tick_rate(&mut server);
    for _ in 0..(10 * rate) {
        server
            .step_with_pressers(&mut [], &mut [&mut presser], 1)
            .unwrap();
        if !presser.cooldown_ready("gate") {
            break;
        }
    }
    assert!(
        !presser.cooldown_ready("gate"),
        "the player's machine learned of the server's cooldown"
    );
    presser.press("patina-proofs-g:pass").unwrap();
    assert_eq!(
        shown(&presser, "gate"),
        [1],
        "predicted against it: no pass, at once"
    );
    support::until_answered(&mut server, &mut presser, &mut []);
    assert_eq!(held(&mut server, me, "gate"), [1], "and none on the server");
    support::quiet(&mut presser);
    assert!(support::notices(&mut server).is_empty());
    server.shutdown().unwrap();
}

/// `on frame` is fuel-limited per frame: a mod's frame systems that pass the frame's
/// fuel (counted after the system returns) frame after frame are switched off after
/// 60 such frames in a row, while the machine's frames go on [P6].
#[test]
fn on_frame_is_held_to_its_fuel_per_frame() {
    let Rig {
        mut server,
        mut presser,
        _tmp,
        ..
    } = rig_parts(&[format!("{MOD_ID}:treadmill")]);
    let mut ran = 0;
    let mut over = 0;
    let mut switched_off = None;
    let mut ran_after = 0;
    for frame in 0..100 {
        server
            .step_with_pressers(&mut [], &mut [&mut presser], 1)
            .unwrap();
        let report = presser.frame(DT);
        assert!(report.required_poisoned.is_none(), "{report:?}");
        if report.ran.contains(MOD_ID) {
            if switched_off.is_some() {
                ran_after += 1;
            }
            ran += 1;
            if presser.frame_stats().last_frame_fuel > manifold_wasm_host_core::frame::FRAME_FUEL {
                over += 1;
            }
        }
        if switched_off.is_none() && report.switched_off.iter().any(|m| m == MOD_ID) {
            switched_off = Some(frame);
        }
    }
    eprintln!(
        "ran {ran}, over {over}, switched off at {switched_off:?}, stats {:?}",
        presser.frame_stats()
    );
    assert!(
        over >= 60,
        "each frame it ran was over its fuel: {over} of {ran}"
    );
    assert!(
        ran >= manifold_wasm_host_core::frame::FRAME_OVERRUN_LIMIT,
        "switched off only after its 60th frame over: {ran}"
    );
    assert!(switched_off.is_some(), "and the report says so");
    assert_eq!(ran_after, 0, "its frame systems run no more");
    server.shutdown().unwrap();
}
