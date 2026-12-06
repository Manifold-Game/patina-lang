//! lang-core-3, I4: `wait until c, at_most: t` and a `wait first` racing several
//! calls [O4, T6; dec:509-510, 516-523], run by the interpreter's world (20 ticks a
//! second).

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::{PLAYER, World};

const AT_MOST: &str = "component T {
    sync var out = 0
    sync var ready = false
    var running: Task? = none

    fn go() {
        let ok = wait until ready, at_most: 2s
        if ok { out = 1 } else { out = 2 }
    }

    on use(player: Player) { running = start go() }
}
";

#[test]
fn at_most_ends_a_wait_until_with_whether_it_came_true() {
    let c = compile(AT_MOST);
    // Never true: `false` when the two seconds are up.
    let mut w = World::new(&c);
    w.call("T.use", &PLAYER).unwrap();
    assert_eq!(w.run(200).unwrap(), 40);
    assert_eq!(w.int("T", "out"), 2);
    // True on the way: `true` then.
    let mut w = World::new(&c);
    w.call("T.use", &PLAYER).unwrap();
    w.advance(10).unwrap();
    w.set_var("T", "ready", &[Val::I32(1)]);
    w.run(200).unwrap();
    assert_eq!(w.int("T", "out"), 1);
    // True already: `true` at once.
    let mut w = World::new(&c);
    w.set_var("T", "ready", &[Val::I32(1)]);
    w.call("T.use", &PLAYER).unwrap();
    assert_eq!(w.run(200).unwrap(), 0);
    assert_eq!(w.int("T", "out"), 1);
}

#[test]
fn at_most_is_for_a_wait_until() {
    let src = "component T {
    fn go() {
        wait 1s, at_most: 2s
    }
}
";
    let diags = crate::support::diagnostics(src);
    assert!(diags.iter().any(|d| d.code == "P0908"), "{diags:?}");
}

/// A race of the calls `arms` (each `name() => value`), with these functions.
fn race(fns: &str, arms: &str) -> String {
    format!(
        "component T {{
    sync var stage = 0
    sync var cleanups = 0
    sync var fast = false
    var running: Task? = none
{fns}
    fn race() {{
        let winner = wait first {{
{arms}
        }}
        stage = winner
    }}

    on use(player: Player) {{ running = start race() }}
}}
"
    )
}

fn run_race(src: &str, fast: bool) -> (i64, i64, i64) {
    let c = compile(src);
    let mut w = World::new(&c);
    w.set_var("T", "fast", &[Val::I32(i32::from(fast))]);
    w.call("T.use", &PLAYER).unwrap();
    let took = w.run(400).unwrap();
    (w.int("T", "stage"), w.int("T", "cleanups"), took)
}

const TWO: &str = "
    fn slow() -> int {
        defer { cleanups += 1 }
        wait 2s
        return 1
    }
    fn quick() -> int {
        defer { cleanups += 10 }
        wait 1s
        return 2
    }
";

#[test]
fn the_second_call_wins_and_the_first_is_cancelled() {
    let src = race(TWO, "            slow() => 1\n            quick() => 2");
    // `quick` returns at one second; `slow`, cancelled where it waits, runs its
    // `defer`.
    assert_eq!(run_race(&src, false), (2, 11, 20));
    // Written the other way round, the same.
    let src = race(TWO, "            quick() => 2\n            slow() => 1");
    assert_eq!(run_race(&src, false), (2, 11, 20));
}

const AT_ONCE: &str = "
    fn slow() -> int {
        defer { cleanups += 1 }
        wait 2s
        return 1
    }
    fn maybe() -> int {
        defer { cleanups += 10 }
        if fast { return 2 }
        wait 3s
        return 2
    }
    fn never() -> int {
        defer { cleanups += 100 }
        wait 9s
        return 3
    }
";

#[test]
fn a_call_that_returns_at_once_wins_and_later_calls_do_not_start() {
    let src = race(
        AT_ONCE,
        "            slow() => 1\n            maybe() => 2\n            never() => 3",
    );
    // `slow` paused first and is rewound to be cancelled; `never` never starts.
    assert_eq!(run_race(&src, true), (2, 11, 0));
    // Otherwise `slow` wins at two seconds, and both others are cancelled.
    assert_eq!(run_race(&src, false), (1, 111, 40));
}

const AGAIN: &str = "
    fn one() -> int {
        defer { cleanups += 1 }
        wait 1s
        return 1
    }
    fn twice() -> int {
        defer { cleanups += 10 }
        wait 1s
        wait 1s
        return 2
    }
";

#[test]
fn a_call_that_paused_again_in_the_pass_another_won_is_cancelled() {
    // At one second `twice` (its frames on top) pauses again, then `one` returns:
    // `twice` is rewound and cancelled.
    let src = race(AGAIN, "            one() => 1\n            twice() => 2");
    assert_eq!(run_race(&src, false), (1, 11, 20));
}

const PASSES: &str = "
    fn three() -> int {
        defer { cleanups += 1 }
        wait 1s
        wait 1s
        wait 1s
        return 1
    }
    fn two() -> int {
        defer { cleanups += 10 }
        wait 1.5s
        wait 2s
        return 2
    }
";

#[test]
fn calls_keep_their_frames_across_passes_in_either_order() {
    // Passes at 1s (three due), 1.5s (two due), 2s (three), 3s (three returns);
    // `two`, due at 3.5s, is cancelled.
    let src = race(PASSES, "            three() => 1\n            two() => 2");
    assert_eq!(run_race(&src, false), (1, 11, 60));
    let src = race(PASSES, "            two() => 2\n            three() => 1");
    assert_eq!(run_race(&src, false), (1, 11, 60));
}
