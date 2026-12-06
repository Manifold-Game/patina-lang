//! Proofs of decided rules of time, waiting, lists and loops (decision-proofs, unit
//! r4/proofs-b), run by the interpreter: a late wake of a
//! `wait first`, a `wait until` that already holds, a loop over the list it began
//! with, `sort_by`'s keys, and a step worked out below 1.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::{PLAYER, World};

fn said(src: &str) -> String {
    patina_interp::front::render(src, &crate::support::diagnostics(src))
}

const LATE: &str = "component R {
    var stage = 0
    var running: Task? = none

    fn race() {
        let winner = wait first {
            3s => 1
            1s => 2
        }
        stage = winner
    }

    on use(player: Player) { running = start race() }
}
";

/// A `wait first` that wakes late, after both of its times passed, finds both arms
/// happened, and the first written wins, not the one due first (O4's tie rule).
#[test]
fn a_late_wake_with_several_passed_time_arms_goes_to_the_first_written() {
    let c = compile(LATE);
    // On time: the arm due first wins.
    let mut w = World::new(&c);
    w.call("R.use", &PLAYER).unwrap();
    w.run(200).unwrap();
    assert_eq!(w.int("R", "stage"), 2, "woken on time, `1s` is first");
    // Late: the clock moves on past both times before the call wakes.
    let mut w = World::new(&c);
    w.call("R.use", &PLAYER).unwrap();
    w.run_due().unwrap();
    assert_eq!(w.tasks.len(), 1, "the race waits");
    w.m.host.now += 200;
    w.run_due().unwrap();
    assert!(w.tasks.is_empty(), "it woke once and finished");
    assert_eq!(w.int("R", "stage"), 1, "woken late, the first written wins");
}

const UNTIL: &str = "component U {
    var ready = false
    var after = 0

    pub fn go() {
        wait until ready
        after += 1
    }
}
";

/// `wait until c` checks `c` first, and doesn't pause when it already holds.
#[test]
fn a_wait_until_that_already_holds_does_not_pause() {
    let c = compile(UNTIL);
    let mut w = World::new(&c);
    w.set_var("U", "ready", &[Val::I32(1)]);
    let task = w.start("U.go", &[]).unwrap();
    assert_eq!(task, None, "it held: no pause, no task");
    assert_eq!(w.int("U", "after"), 1, "the next line ran at once");
    // It pauses when it doesn't hold, and goes on once it does.
    let mut w = World::new(&c);
    let task = w.start("U.go", &[]).unwrap();
    assert!(task.is_some(), "it waits");
    assert_eq!(w.int("U", "after"), 0);
    w.set_var("U", "ready", &[Val::I32(1)]);
    w.advance(2).unwrap();
    assert_eq!(w.int("U", "after"), 1);
}

const OVER: &str = "component L {
    var xs = [1, 2, 3]
    var turns = 0
    var seen = 0
    var waited = 0
    var running: Task? = none

    pub fn go() {
        for x in xs {
            xs.add(x * 10)
            if xs.count > 4 { xs.remove(at: 0) }
            turns += 1
            seen = seen * 10 + x
        }
    }

    fn slow() {
        for x in xs {
            wait 1s
            waited = waited * 10 + x
        }
    }

    on use(player: Player) { running = start slow() }
}
";

/// A `for` goes over the list as it was when it began: items added or taken out
/// inside it, or while it waits, are not its items.
#[test]
fn a_loop_goes_over_the_list_as_it_was_when_it_began() {
    let c = compile(OVER);
    let mut w = World::new(&c);
    w.call("L.go", &[]).unwrap();
    assert_eq!(w.int("L", "turns"), 3, "three items when it began");
    assert_eq!(w.int("L", "seen"), 123, "in their order then");
    // While it waits, the list is changed from outside: the loop keeps its items.
    let mut w = World::new(&c);
    w.call("L.use", &PLAYER).unwrap();
    w.advance(5).unwrap();
    w.call("L.go", &[]).unwrap();
    w.run(400).unwrap();
    assert_eq!(w.int("L", "waited"), 123, "the items it began with");
}

const KEYS: &str = "struct Ev {
    n: int
    f: float
    d: distance
    t: time
    at: Moment
}

component K {
    var by_float = 0
    var by_distance = 0
    var by_time = 0
    var by_moment = 0

    fn digits(xs: [Ev]) -> int {
        var s = 0
        for e in xs { s = s * 10 + e.n }
        return s
    }

    pub fn go(start: Moment) {
        let zero = 0.0
        let nan = zero / zero
        let xs = [
            Ev(n: 1, f: nan, d: 3m, t: 20s, at: start + 3min),
            Ev(n: 2, f: 2.5, d: 1m, t: 1min, at: start + 1s),
            Ev(n: 3, f: -1.0, d: 2m, t: 5s, at: start - 1h),
            Ev(n: 4, f: nan, d: 50cm, t: 2s, at: start),
            Ev(n: 5, f: 0.5, d: 2m, t: 30s, at: start + 1d),
        ]
        by_float = digits(xs.sort_by(e => e.f))
        by_distance = digits(xs.sort_by(e => e.d))
        by_time = digits(xs.sort_by(e => e.t))
        by_moment = digits(xs.sort_by(e => e.at))
    }
}
";

/// `sort_by` keys: a float that is not a number goes last, keeping its order; a
/// quantity orders by its size; a moment by when it is.
#[test]
fn sort_by_puts_a_nan_last_and_orders_quantities_and_moments() {
    let c = compile(KEYS);
    let mut w = World::new(&c);
    w.call("K.go", &[Val::I64(1_000_000_000)]).unwrap();
    assert_eq!(
        w.int("K", "by_float"),
        35214,
        "-1.0, 0.5, 2.5, then the NaNs"
    );
    assert_eq!(w.int("K", "by_distance"), 42351, "50cm, 1m, 2m, 2m, 3m");
    assert_eq!(w.int("K", "by_time"), 43152, "2s, 5s, 20s, 30s, 1min");
    assert_eq!(
        w.int("K", "by_moment"),
        34215,
        "an hour before, …, a day after"
    );
}

/// A `bool` or an enum key is refused: neither has an order.
#[test]
fn sort_by_refuses_an_enum_key() {
    let got = said(
        "enum Side { left, right }

component K {
    var n = 0

    pub fn go() {
        let xs = [Side.left, Side.right]
        let ys = xs.sort_by(x => x)
        let zs = [true, false].sort_by(x => x)
    }
}
",
    );
    assert_eq!(
        got.matches("`sort_by` needs something it can put in order")
            .count(),
        2,
        "{got}"
    );
}

const STEP: &str = "component S {
    var n = 0
    var turns = 0

    pub fn go(by: int) {
        n = 1
        for i in 0..10 step by {
            turns += 1
        }
        n = 2
    }
}
";

/// A step worked out below 1 fails the run at the line; one of 1 or more counts.
#[test]
fn a_step_worked_out_below_1_fails_the_run_at_the_line() {
    let c = compile(STEP);
    let mut w = World::new(&c);
    w.call("S.go", &[Val::I64(5)]).unwrap();
    assert_eq!((w.int("S", "n"), w.int("S", "turns")), (2, 3), "0, 5, 10");
    for by in [0, -2] {
        let mut w = World::new(&c);
        let got = w.call("S.go", &[Val::I64(by)]);
        assert!(got.is_err(), "a step of {by} fails the run: {got:?}");
        assert_eq!(w.m.line, 7, "at the loop's line");
        assert_eq!(w.int("S", "turns"), 0, "no turn ran");
    }
}

const RACE_UNTIL: &str = "component Q {
    var ready = false
    var won = 0

    fn work() {
        wait until ready
    }

    pub fn go() {
        won = wait first {
            work() => 1
            10s => 2
        }
    }
}
";

/// A race whose call waits on something other than time checks every tick: the
/// call's `wait until` is seen to hold within a tick of its becoming true, long
/// before the race's other arm is due.
#[test]
fn a_race_over_a_call_that_waits_until_checks_every_tick() {
    let c = compile(RACE_UNTIL);
    let mut w = World::new(&c);
    let task = w.start("Q.go", &[]).unwrap();
    assert!(task.is_some(), "the race waits");
    w.advance(5).unwrap();
    assert_eq!(w.int("Q", "won"), 0, "nothing has happened yet");
    w.set_var("Q", "ready", &[Val::I32(1)]);
    w.advance(2).unwrap();
    assert_eq!(
        w.int("Q", "won"),
        1,
        "the call's arm won within a tick or two"
    );
    assert!(w.m.host.now < 200, "long before the 10s arm");
}
