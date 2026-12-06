//! A `wait first` whose arm already holds when the race starts (the "known gap" of
//! the wait review; O4, question 4 of the pt-ir spec).

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::{PLAYER, World};

fn fresh_race(arms: &str) -> String {
    format!(
        "component T {{
    sync var stage = 0
    sync var touched = 0
    sync var cleanups = 0
    sync var ready = false
    sync var slow_path = true
    var running: Task? = none

    fn work() {{
        touched += 1
        defer {{ cleanups += 1 }}
        if slow_path {{
            wait 1s
        }}
    }}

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

/// What a fresh race did: the stage it set, how often the call arm's code began,
/// and how many ticks it took.
fn run_race(arms: &str, ready: bool, slow_path: bool) -> (i64, i64, i64) {
    let c = compile(&fresh_race(arms));
    let mut w = World::new(&c);
    w.set_var("T", "ready", &[Val::I32(i32::from(ready))]);
    w.set_var("T", "slow_path", &[Val::I32(i32::from(slow_path))]);
    w.call("T.use", &PLAYER).unwrap();
    let took = w.run(200).unwrap();
    (w.int("T", "stage"), w.int("T", "touched"), took)
}

/// An arm that already holds when the race starts wins before any call arm is
/// started, and costs no tick [O4, question 4 of the spec].
#[test]
fn an_arm_that_already_holds_wins_before_the_call_starts() {
    let arms = "            work() => 1\n            until ready => 2\n            5s => 3";
    assert_eq!(
        run_race(arms, true, true),
        (2, 0, 0),
        "`until` held at the start"
    );
    // Nothing holds: the call starts, and wins when it returns.
    assert_eq!(run_race(arms, false, true), (1, 1, 20));
    // A call that returns at once has happened; nothing else had.
    assert_eq!(run_race(arms, false, false), (1, 1, 0));
    // And loses to an arm that already held, though it would return at once.
    assert_eq!(run_race(arms, true, false), (2, 0, 0));
    // A time of no ticks is due at the start.
    let zero = "            work() => 1\n            0s => 3";
    assert_eq!(run_race(zero, false, false), (3, 0, 0));
    // Among arms that hold, the first written wins.
    let both = "            0s => 3\n            until ready => 2\n            work() => 1";
    assert_eq!(run_race(both, true, true), (3, 0, 0));
    let both = "            until ready => 2\n            0s => 3\n            work() => 1";
    assert_eq!(run_race(both, true, true), (2, 0, 0));
}
