//! A motion started before a code reload has its end handled after it by the same
//! rule (decisions, "Input and prediction"), on the test mod
//! `tests/mods/patina-r7-proofs-4-a`: the presser's `Tally` shoves its body east for
//! two seconds on `spot` (`Shove`, `scripts/shove.pta`), and `Tally` and `Hook` both
//! hear its end. The code reloads on both machines while the motion runs, `Tally`'s
//! handler now counting 10 an end; the time runs out after the reload.
//!
//! - `a_motion_started_before_a_reload_is_handled_after_it_by_the_same_rule`: every
//!   hearing component heard the end once, with the reloaded code (`Tally` 10, and
//!   `Hook` told `timed_out`), on the presser's machine and the server alike, with
//!   nothing undone or failed.

mod proofs_r7_a_rig;
mod support;

use proofs_r7_a_rig::{MOD, key, rig};

/// A second hearer of the body's motions' ends.
const TALLY: &str = "// Test-only (proofs_r7_a_reload.rs): a second hearer of a motion's end.
component Tally {
    sync var ends = 0

    predicted on press(@patina-r7-proofs-4-a:spot) {
        entity.motion.start(Shove(speed: 1m/s), until: .after(2s))
    }

    predicted on entity.motion.ended(why: MotionEnd) {
        ends += 1
    }
}
";

/// `Hook`'s shoves and why its motion ended (a `MotionEnd` case: 6 timed out).
fn hook_of(b: &[u8]) -> (i64, Option<i64>) {
    let mut at = 0;
    let shoves = support::int_at(b, &mut at);
    let _ = proofs_r7_a_rig::vec3_option(b, &mut at);
    let tag = b[at];
    at += 1;
    (shoves, (tag == 1).then(|| i64::from(b[at])))
}

#[test]
fn a_motion_started_before_a_reload_is_handled_after_it_by_the_same_rule() {
    let mut r = rig(&[("scripts/tally.pta", TALLY)], &["hook", "tally"], true);
    r.presser.look(-std::f32::consts::FRAC_PI_2, -0.6);
    r.step(10);
    support::watch(&mut r.server, &mut r.presser, &mut []);
    r.step(4);
    let start = r
        .presser
        .predicted_at(r.presser.next_input_tick() - 1)
        .unwrap()
        .x;
    r.presser.press(&key("spot")).unwrap();
    r.step(4);
    // The motion runs; no end yet.
    assert_eq!(support::ints(&r.shown("tally"))[0], 0);
    let edited = TALLY.replace("ends += 1", "ends += 10");
    r.session
        .save("tally.pta", &edited)
        .unwrap_or_else(|e| panic!("the edit compiles: {e:#?}"));
    support::reload::reloaded_on_presser(&mut r.server, &mut r.presser, &mut [], MOD);
    let now = r
        .presser
        .predicted_at(r.presser.next_input_tick() - 1)
        .unwrap()
        .x;
    assert!(
        now > start,
        "the motion ran up to the reload: {start} to {now}"
    );
    assert_eq!(support::ints(&r.shown("tally"))[0], 0, "not ended yet");
    let rate = support::tick_rate(&mut r.server);
    r.step(2 * rate);
    let end = r
        .presser
        .predicted_at(r.presser.next_input_tick() - 1)
        .unwrap()
        .x;
    assert!(
        (end - start - 2.0).abs() < 0.05,
        "two seconds at 1 m/s: {start} to {end}"
    );
    assert_eq!(
        support::ints(&r.shown("tally"))[0],
        10,
        "the end, after the reload, ran the reloaded handler once here"
    );
    assert_eq!(
        hook_of(&r.shown("hook")).1,
        Some(6),
        "and Hook heard it: timed out"
    );
    r.until_answered();
    r.step(2 * proofs_r7_a_rig::LATENCY + 4);
    assert_eq!(
        support::ints(&r.held("tally"))[0],
        10,
        "and once on the server"
    );
    assert_eq!(hook_of(&r.held("hook")).1, Some(6));
    assert_eq!(support::ints(&r.shown("tally"))[0], 10);
    assert!(r.presser.take_undone().is_empty(), "nothing undone");
    support::quiet(&mut r.presser);
    assert!(r.notices().is_empty(), "{:#?}", r.notices());
    r.server.shutdown().unwrap();
}
