//! A timer (`on every`, rung 9, T5) as the PIR interpreter runs it: it keeps time,
//! and a run that fails does not end it. The test plays the engine's part in a
//! failure: the failed run's task is cancelled, and resumed once more to clean up.
//!
//! - A run that fails after its first wait is cleaned up by the clean-up that stands
//!   first in the timer's function, which starts the next call a whole interval on.
//! - A call whose first lines fail (its interval is no time to wait) has reached no
//!   clean-up. A timer's runs all the same, and the next call waits a second before
//!   it looks at the interval again; while there is none, that is one failure a
//!   second.

use patina_interp::front::compile;
use patina_interp::world::{Resumed, World};
use patina_interp::{Trap, Val};

const BEACON: &str = "component Beacon {
    let gap = 0.5s
    sync var beats = 0

    on every gap {
        beats += 1
    }
}
";

const STARTER: &str = "Beacon.every gap";

fn gap(w: &mut World<'_>, seconds: f64) {
    w.set_var("Beacon", "gap", &[Val::F64(seconds)]);
}

/// The one paused call there is.
fn only(w: &World<'_>) -> i64 {
    assert_eq!(w.tasks.len(), 1, "one paused call");
    w.tasks[0].id
}

/// The engine's part when a resume of `id` fails: the task is cancelled and
/// resumed once more, which is its clean-up.
fn cleaned_up(w: &mut World<'_>, id: i64) {
    w.cancel(id);
    assert_eq!(w.resume(id).unwrap(), Resumed::Cancelled);
}

fn says_no_interval(e: Trap) {
    match e {
        Trap::Fault { reason, .. } => assert!(
            reason.starts_with("`every` needs a time above zero between runs"),
            "{reason}"
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_timer_keeps_time() {
    let c = compile(BEACON);
    let mut w = World::new(&c);
    let rate = w.m.host.rate;
    w.call(STARTER, &[]).unwrap();
    // Its first run is somewhere inside the first interval; from there one every
    // half second.
    let mut ran_at = Vec::new();
    let mut beats = 0;
    for tick in 0..rate * 3 {
        w.advance(1).unwrap();
        let now = w.int("Beacon", "beats");
        if now != beats {
            beats = now;
            ran_at.push(tick);
        }
    }
    assert!(ran_at.len() >= 5, "{ran_at:?}");
    assert!(ran_at[0] <= rate / 2, "{ran_at:?}");
    for pair in ran_at.windows(2) {
        assert_eq!(pair[1] - pair[0], rate / 2, "{ran_at:?}");
    }
    only(&w);
}

#[test]
fn a_run_that_fails_starts_the_next_a_whole_interval_on() {
    let c = compile(BEACON);
    let mut w = World::new(&c);
    let rate = w.m.host.rate;
    w.call(STARTER, &[]).unwrap();
    w.advance(rate).unwrap();
    let before = w.int("Beacon", "beats");
    assert!(before >= 1);
    // The interval stops being a time to wait: the next run does its work, reads
    // the interval for its next wait, and fails there with words.
    gap(&mut w, 0.0);
    let id = only(&w);
    let mut failed = None;
    for _ in 0..rate {
        if let Err(e) = w.advance(1) {
            failed = Some(e);
            break;
        }
    }
    says_no_interval(failed.expect("the run fails"));
    // (The engine undoes the run; the interpreter does not, and the beat it made
    // stays.) Its clean-up starts the next call.
    cleaned_up(&mut w, id);
    let next = only(&w);
    assert_ne!(next, id);
    // Which reads the interval in its first lines, and fails there: it has reached
    // no clean-up of its own, and the timer's runs all the same.
    says_no_interval(w.resume(next).unwrap_err());
    cleaned_up(&mut w, next);
    let retry = only(&w);
    assert_ne!(retry, next);
    // That call waits a second and reads nothing: nothing fails meanwhile.
    let beats = w.int("Beacon", "beats");
    w.advance(rate - 2).unwrap();
    assert_eq!(only(&w), retry);
    assert_eq!(w.int("Beacon", "beats"), beats);
    // The interval put right before the second is up: the timer goes on.
    gap(&mut w, 0.5);
    w.advance(rate * 2).unwrap();
    assert!(
        w.int("Beacon", "beats") >= beats + 2,
        "{} then {}",
        beats,
        w.int("Beacon", "beats")
    );
    only(&w);
}

#[test]
fn a_timer_whose_first_lines_fail_tries_again_each_second() {
    let c = compile(BEACON);
    let mut w = World::new(&c);
    let rate = w.m.host.rate;
    gap(&mut w, 0.0);
    w.call(STARTER, &[]).unwrap();
    // Its first lines fail: the call has reached no clean-up, and the timer's runs
    // all the same.
    let first = only(&w);
    says_no_interval(w.resume(first).unwrap_err());
    cleaned_up(&mut w, first);
    // For as long as there is no interval: a second's wait that reads nothing, then
    // a failure where the interval is read, whose clean-up starts another such
    // wait.
    let mut waiting = only(&w);
    assert_ne!(waiting, first);
    for _ in 0..3 {
        w.advance(rate - 1).unwrap();
        assert_eq!(only(&w), waiting, "still waiting its second");
        // (The tick the wait ends on is run by hand, so that the failure is this
        // test's to see.)
        w.m.host.now += 1;
        says_no_interval(w.resume(waiting).unwrap_err());
        cleaned_up(&mut w, waiting);
        let next = only(&w);
        assert_ne!(next, waiting);
        waiting = next;
    }
    assert_eq!(w.int("Beacon", "beats"), 0);
    gap(&mut w, 0.5);
    w.advance(rate * 2).unwrap();
    assert!(w.int("Beacon", "beats") >= 2);
    only(&w);
}
