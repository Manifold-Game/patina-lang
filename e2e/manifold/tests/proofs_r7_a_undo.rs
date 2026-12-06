//! An undone prediction (decisions, "Input and prediction": P2), on the test mod
//! `tests/mods/patina-r7-proofs-4-a` (`scripts/shove.pta`): the presser's `Hook`
//! shoves its body east for half a second on a press, and its `defer` plays a cue.
//! The server's cooldown `gate`, started there alone, makes the server's run return
//! at its first line, so the presser's prediction is undone.
//!
//! - `an_undone_prediction_runs_no_defer_and_its_motion_is_taken_back`: the press
//!   shows a shove and plays the `defer`'s cue on the presser's machine at once, and
//!   its body moves east by its own prediction. The server's answer undoes it: the
//!   cue stops and no cue plays (undoing isn't ending, so the `defer` doesn't run
//!   again), the count is the server's, and the motion leaves the presser's timeline:
//!   its steps are predicted again from the press, so its body stands, and stood at
//!   every one of those input ticks, where it was before the press, as the server's
//!   did.

mod proofs_r7_a_rig;
mod support;

use manifold_mod_test::PlayedCue;
use proofs_r7_a_rig::{key, rig};

/// The server's own cooldown `gate` on `body`, which the presser can't know of yet.
fn start_server_gate(server: &mut manifold_mod_test::Server, body: u64) {
    let gate = key("gate");
    server
        .with_world(move |world| {
            manifold_server_state::reactions::start_cooldown(
                world,
                manifold_ecs::Entity::from_bits(body).unwrap().0,
                manifold_gameplay::reaction::CooldownKey::of(&gate),
                0,
                1_000_000,
            );
        })
        .unwrap();
}

#[test]
fn an_undone_prediction_runs_no_defer_and_its_motion_is_taken_back() {
    let mut r = rig(&[], &["hook"], true);
    // Looking down to the east, where the shove goes.
    r.presser.look(-std::f32::consts::FRAC_PI_2, -0.6);
    r.step(10);
    let before = r.presser.position();
    assert!(
        (support::position(&mut r.server, r.body) - before).length() < 1e-3,
        "both machines start from one place: {before}"
    );
    start_server_gate(&mut r.server, r.body);
    r.presser.take_cues();

    let pressed = r.presser.press(&key("shove")).unwrap();
    assert_eq!(support::ints(&r.shown("hook"))[0], 1, "the shove, at once");
    let cues = r.presser.take_cues();
    assert_eq!(cues.played.len(), 1, "the defer's cue: {cues:?}");
    let cue = match &cues.played[0] {
        PlayedCue::Sound { id, key } => {
            assert_eq!(key, "base:hook_thunk");
            *id
        }
        other => panic!("{other:?}"),
    };
    // The presser's body moves by its own prediction of the shove.
    r.step(3);
    let moved = r.presser.position();
    assert!(
        moved.x - before.x > 0.1,
        "the predicted shove moved the body east: {before} -> {moved}"
    );
    assert!(r.presser.ledger_len() >= 1, "before the server's answer");

    // The answer differs: undone.
    let (_, stopped) = r.until_answered();
    assert_eq!(stopped, vec![cue], "the cue stopped where it plays");
    assert_eq!(r.presser.take_undone().len(), 1, "one reaction taken back");
    let now = r.presser.next_input_tick() - 1;
    assert_eq!(support::ints(&r.shown("hook"))[0], 0, "the server's count");
    // The motion left the timeline and its steps were predicted again: the body
    // stands where it stood, and stood there at each input tick since the press.
    let back = r.presser.position();
    assert!(
        (back - before).length() < 1e-3,
        "the body is back where it was: {before} -> {moved} -> {back}"
    );
    for t in pressed..=now {
        let at = r
            .presser
            .predicted_at(t)
            .unwrap_or_else(|| panic!("input tick {t} is in the ring"));
        assert!(
            (at - before).length() < 1e-3,
            "input tick {t} predicted again without the shove: {at}, before {before}"
        );
        if let Some(server) = r.presser.server_at(t) {
            assert!(
                (server - at).length() < 1e-3,
                "and the server's body at {t} stood there too: {server}"
            );
        }
    }
    // Undoing isn't ending: nothing more plays, a while later either, and the body
    // stays.
    r.step(40);
    let later = r.presser.take_cues();
    assert!(
        later.played.is_empty(),
        "no cue played after the undo: {later:?}"
    );
    assert!((r.presser.position() - before).length() < 1e-3);
    assert_eq!(support::ints(&r.held("hook"))[0], 0);
    assert!(r.presser.local_problems().is_empty(), "nothing failed here");
    assert!(r.notices().is_empty(), "{:#?}", r.notices());
    r.server.shutdown().unwrap();
}
