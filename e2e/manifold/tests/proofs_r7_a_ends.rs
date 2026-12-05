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
//! - `an_end_a_step_decides_sees_the_body_that_step_began_from`: a motion whose own
//!   `step` returns `.end(.hit_wall)` (on `stamp`) or `.end(.ledge)` (on `spot`) at its
//!   ninth step, having lifted the body up and east, so the body is in the air and
//!   keeps moving after: the handler saw the body that ending step began from (as a
//!   timeout's does), not the body after it, on both machines alike. This is the
//!   engine as built; the decision (2026-11-13) says such an end sees the body after
//!   that step.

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
    ready_with(&[], &["hook"])
}

fn ready_with(scripts: &[(&str, &str)], components: &[&str]) -> (Rig, f32) {
    let mut r = rig(scripts, components, true);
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

/// A motion that lifts the body up and east and ends itself, at its ninth step, the
/// way its own `step` says: at a wall (`stamp`) or a ledge (`spot`).
const STOPS: &str = "// Test-only (proofs_r7_a_ends.rs): ends a step decides.
struct Stopper: Motion {
    speed: speed
    steps: int
    ledge: bool

    fn step(body: Body, input: StepInput) -> Step {
        if input.step >= steps {
            if ledge {
                return .end(.ledge)
            }
            return .end(.hit_wall)
        }
        let east: Vec3 = .east
        let up: Vec3 = .up
        return .keep(east * speed + up * speed)
    }
}

component Stops {
    sync var starts = 0

    predicted on press(@patina-r7-proofs-4-a:stamp) {
        starts += 1
        entity.motion.start(Stopper(speed: 4m/s, steps: 8, ledge: false))
    }

    predicted on press(@patina-r7-proofs-4-a:spot) {
        starts += 1
        entity.motion.start(Stopper(speed: 4m/s, steps: 8, ledge: true))
    }
}
";

/// Where the handler's aim (down to the east) meets the floor from the body that
/// input tick `t`'s step left: the eye's height over the floor, ahead.
fn met_from(r: &Rig, floor: f32, t: u64) -> f64 {
    let p = r.presser.predicted_at(t).unwrap();
    f64::from(p.x) + f64::from(p.y - floor + EYE) / f64::from(-PITCH).tan()
}

fn step_decided(action: &str, why: i64) {
    let (mut r, step) = ready_with(&[("scripts/stops.pta", STOPS)], &["hook", "stops"]);
    let before = r.presser.next_input_tick() - 1;
    let floor = r.presser.predicted_at(before).unwrap().y;
    let pressed = r.presser.press(&key(action)).unwrap();
    r.step(40);
    let last = r.presser.next_input_tick() - 1;
    let (_, met, seen_why) = hook_of(&r.shown("hook"));
    assert_eq!(seen_why, Some(why), "the step's own end");
    let met = met.expect("the end's handler met the floor");
    // The motion's first step: the first tick that moved the body east.
    let first = (pressed..=last)
        .find(|t| (east_by(&r, *t) - step).abs() < 1e-4)
        .expect("the motion moved the body");
    // Its steps 0..8 kept moving; step 8 (input tick first + 8) ended it.
    let ended = first + 8;
    for t in first..ended {
        let p = r.presser.predicted_at(t).unwrap();
        let q = r.presser.predicted_at(t - 1).unwrap();
        assert!(
            (p.x - q.x - step).abs() < 1e-4 && (p.y - q.y - step).abs() < 1e-4,
            "tick {t} was a step of the motion"
        );
    }
    let after = met_from(&r, floor, ended);
    let began = met_from(&r, floor, ended - 1);
    assert!(
        (after - began).abs() > 0.01,
        "the ending step moved the body: {after} and {began}"
    );
    assert!(
        (met[0] - began).abs() < 0.01,
        "the handler saw the body the ending step began from: met {} ({after} after, {began} before; tick {ended})",
        met[0]
    );
    r.until_answered();
    r.step(2 * proofs_r7_a_rig::LATENCY + 4);
    let (_, s_met, s_why) = hook_of(&r.held("hook"));
    assert_eq!(s_why, Some(why));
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
fn an_end_a_step_decides_sees_the_body_that_step_began_from() {
    // `MotionEnd`: 2 hit_wall, 3 ledge.
    step_decided("stamp", 2);
    step_decided("spot", 3);
}
