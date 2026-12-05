//! Which body a motion's end handler sees (decisions, "Input and prediction"), on the
//! test mod `tests/mods/patina-r7-proofs-4-a` (`scripts/shove.pta`): the presser's
//! `Hook` shoves its body east at 4 m/s, and its `predicted on entity.motion.ended`
//! keeps where its aim (down to the east) met the floor, so where the body it was
//! handed stood, and why it ended. The presser's body is predicted on its own
//! machine, whose ring keeps where it stood after each input tick's step.
//!
//! - `an_end_by_time_sees_the_body_its_step_began_from`: half a second's shove ends
//!   `timed_out`, decided before the step: the handler saw the body after the shove's
//!   last step, the one the ending step began from, on both machines alike.
//! - `an_end_by_input_sees_the_body_of_its_input_frame`: a shove held on a key ends
//!   `released` at the input tick that lets go, as a press would see it: the body that
//!   tick's step began from, on both machines alike.
//!
//! An end a step decides at a wall or a ledge is not reachable from Patina: it needs a
//! motion that asks the engine to stop it there (its stop mask), which Patina's
//! `motion.start` never sets.

mod proofs_r7_a_rig;
mod support;

use proofs_r7_a_rig::{Rig, key, rig, vec3_option};

/// The pitch the handler's aim looks down at.
const PITCH: f32 = -0.6;
/// The presser body's eye above its feet (`support::player_pack`).
const EYE: f32 = 1.6;

/// `Hook`'s synced part: its shoves, where the end's aim met the floor and why it
/// ended (a `MotionEnd` case: 1 released, 6 timed out).
fn hook_of(b: &[u8]) -> (i64, Option<[f64; 3]>, Option<i64>) {
    let mut at = 0;
    let shoves = support::int_at(b, &mut at);
    let met = vec3_option(b, &mut at);
    let tag = b[at];
    at += 1;
    // An enum's case is a plain varint (one byte here), not a zigzagged int.
    let why = (tag == 1).then(|| i64::from(b[at]));
    (shoves, met, why)
}

/// The input tick whose step left the body where the handler's aim says it stood:
/// the aim met the floor `EYE / tan(-PITCH)` east of the body's feet. The body stands
/// there from that tick on (the motion has ended), so it is the first tick there.
fn seen_at(r: &Rig, met: [f64; 3], from: u64, to: u64) -> u64 {
    let ahead = f64::from(EYE) / f64::from(-PITCH).tan();
    let x = met[0] - ahead;
    let found: Vec<u64> = (from..=to)
        .filter(|t| {
            r.presser
                .predicted_at(*t)
                .is_some_and(|p| (f64::from(p.x) - x).abs() < 0.01)
        })
        .collect();
    let seen = (from..=to)
        .map(|t| (t, r.presser.predicted_at(t).map(|p| p.x)))
        .collect::<Vec<_>>();
    assert!(
        !found.is_empty(),
        "no input tick left the body at x {x}: {seen:?}"
    );
    assert!(
        found.windows(2).all(|w| w[1] == w[0] + 1) && found.last() == Some(&to),
        "the body stayed at x {x} from the tick it got there: {found:?} of {seen:?}"
    );
    found[0]
}

/// How far east input tick `t`'s step moved the presser's body.
fn east_by(r: &Rig, t: u64) -> f32 {
    r.presser.predicted_at(t).unwrap().x - r.presser.predicted_at(t - 1).unwrap().x
}

fn ready() -> (Rig, f32) {
    let mut r = rig(&[], &["hook"], true);
    // Looking down to the east.
    r.presser.look(-std::f32::consts::FRAC_PI_2, PITCH);
    r.step(10);
    support::watch(&mut r.server, &mut r.presser, &mut []);
    r.step(4);
    let step = 4.0 / support::tick_rate(&mut r.server) as f32;
    (r, step)
}

#[test]
fn an_end_by_time_sees_the_body_its_step_began_from() {
    let (mut r, step) = ready();
    let pressed = r.presser.press(&key("shove")).unwrap();
    let rate = support::tick_rate(&mut r.server);
    r.step(rate);
    let last = r.presser.next_input_tick() - 1;
    let (shoves, met, why) = hook_of(&r.shown("hook"));
    assert_eq!((shoves, why), (1, Some(6)), "one shove, ended timed_out");
    let met = met.expect("the end's handler met the floor");
    let k = seen_at(&r, met, pressed.saturating_sub(1), last);
    // Tick k's step was the shove's (4 m/s east); the next one, the step its end was
    // decided before, wasn't: the handler saw the body that step began from.
    assert!(
        (east_by(&r, k) - step).abs() < 1e-4,
        "tick {k} was a step of the shove: {} m",
        east_by(&r, k)
    );
    assert!(
        (east_by(&r, k + 1) - step).abs() > 1e-3,
        "tick {} was not: {} m",
        k + 1,
        east_by(&r, k + 1)
    );
    for t in k + 1..=last {
        assert!((east_by(&r, t) - step).abs() > 1e-3, "no shove at {t}");
    }
    r.until_answered();
    r.step(2 * proofs_r7_a_rig::LATENCY + 4);
    let (s_shoves, s_met, s_why) = hook_of(&r.held("hook"));
    assert_eq!((s_shoves, s_why), (1, Some(6)));
    let s_met = s_met.expect("the server's handler met the floor");
    for i in 0..3 {
        assert!(
            (s_met[i] - met[i]).abs() < 1e-4,
            "both machines' handlers saw one body: {met:?} and {s_met:?}"
        );
    }
    assert!(r.presser.take_undone().is_empty(), "nothing undone");
    support::quiet(&mut r.presser);
    assert!(r.notices().is_empty(), "{:#?}", r.notices());
    r.server.shutdown().unwrap();
}

#[test]
fn an_end_by_input_sees_the_body_of_its_input_frame() {
    let (mut r, step) = ready();
    let hold = key("hold");
    let pressed = r.presser.hold(&[&hold]).unwrap();
    r.step(1);
    for _ in 0..11 {
        r.presser.hold(&[&hold]).unwrap();
        r.step(1);
    }
    let released = r.presser.idle();
    r.step(1);
    r.step(10);
    let last = r.presser.next_input_tick() - 1;
    let (_, met, why) = hook_of(&r.shown("hook"));
    assert_eq!(why, Some(1), "ended released");
    let met = met.expect("the end's handler met the floor");
    let k = seen_at(&r, met, pressed.saturating_sub(1), last);
    assert_eq!(
        k,
        released - 1,
        "the handler saw the body the release's input tick began from"
    );
    assert!(
        (east_by(&r, k) - step).abs() < 1e-4,
        "the tick before was the shove's: {} m",
        east_by(&r, k)
    );
    assert!((east_by(&r, released) - step).abs() > 1e-3);
    r.until_answered();
    r.step(2 * proofs_r7_a_rig::LATENCY + 4);
    let (_, s_met, s_why) = hook_of(&r.held("hook"));
    assert_eq!(s_why, Some(1));
    let s_met = s_met.expect("the server's handler met the floor");
    for i in 0..3 {
        assert!(
            (s_met[i] - met[i]).abs() < 1e-4,
            "both machines' handlers saw one body: {met:?} and {s_met:?}"
        );
    }
    assert!(r.presser.take_undone().is_empty(), "nothing undone");
    support::quiet(&mut r.presser);
    assert!(r.notices().is_empty(), "{:#?}", r.notices());
    r.server.shutdown().unwrap();
}
