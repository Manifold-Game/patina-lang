//! `defer`s, loop places and blocks (review findings IR-F4 = W10, IR-F6 = W7,
//! IR-F7 = W12a): the compiler-made values of a body (a loop's place, a `defer`'s
//! "reached" flag) belong to their statement, however often and in whatever order
//! lowering meets it, and a `defer` runs when its own block ends, in a function that
//! waits as in one that doesn't.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::{PLAYER, World};

/// A `for` inside a `defer`, then a `for` with a wait in it: the waiting loop keeps
/// its place across each wait and ends [IR-F4].
#[test]
fn a_loop_in_a_defer_does_not_take_a_later_loops_place() {
    let c = compile(
        "component Drill {
    sync var seen = 0
    sync var cleanups = 0
    var running: Task? = none

    fn loops() {
        defer {
            for n in [1, 2] { cleanups = cleanups * 10 + n }
        }
        for n in [30, 20, 10] {
            seen = seen * 100 + n
            wait 1s
        }
    }

    on use(player: Player) { running = start loops() }
}
",
    );
    let mut w = World::new(&c);
    w.call("Drill.use", &PLAYER).unwrap();
    let took = w.run(400).expect("the loop ends");
    assert_eq!(w.int("Drill", "seen"), 302_010);
    assert_eq!(
        w.int("Drill", "cleanups"),
        12,
        "the defer ran once, at the end"
    );
    assert_eq!(took, 60);
}

/// The same with a wait between the two, and two loops in the defer: every loop
/// has its own place.
#[test]
fn loops_keep_their_own_places_whatever_stands_between() {
    let c = compile(
        "component Drill {
    sync var seen = 0
    sync var cleanups = 0
    var running: Task? = none

    fn loops() {
        defer {
            for n in [1, 2] { cleanups = cleanups * 10 + n }
            for n in [3] { cleanups = cleanups * 10 + n }
        }
        wait 1s
        for a in [1, 2] {
            for b in [1, 2, 3] {
                seen = seen * 100 + a * 10 + b
                wait 1s
            }
            if a == 2 { return }
        }
    }

    on use(player: Player) { running = start loops() }
}
",
    );
    let mut w = World::new(&c);
    w.call("Drill.use", &PLAYER).unwrap();
    w.run(400).expect("the loops end");
    assert_eq!(w.int("Drill", "seen"), 111_213_212_223);
    assert_eq!(w.int("Drill", "cleanups"), 123);
}

/// A function whose body holds one block with a `defer` in it. `trace` gets a digit
/// at each step: 2 in the block, 4 after a wait inside the block, 1 when the defer
/// runs, 3 after the block.
fn block_fn(block: &str, wait_in: bool, wait_after: bool) -> String {
    let inside = if wait_in {
        "wait 1s\n            trace = trace * 10 + 4"
    } else {
        ""
    };
    let after = if wait_after { "wait 1s" } else { "" };
    // Only a function that waits can be started.
    let starter = if wait_in || wait_after {
        "on use(player: Player) { running = start go() }"
    } else {
        ""
    };
    let block = block
        .replace("{BODY}", &format!(
            "defer {{ trace = trace * 10 + 1 }}\n            trace = trace * 10 + 2\n            {inside}"
        ));
    format!(
        "enum Mode {{ a, b }}
enum Oops {{ low, high }}

component T {{
    sync var trace = 0
    sync var mode = Mode.a
    sync var flag = true
    var running: Task? = none

    fn risky(n: int) -> int fails Oops {{
        if n < 0 {{ fail .low }}
        return n
    }}

    fn maybe() -> int? {{
        return 4
    }}

    fn go() {{
        {block}
        {after}
        trace = trace * 10 + 3
    }}

    {starter}
    on touch(other: Entity) {{ go() }}
}}
"
    )
}

/// Each kind of block a `defer` can stand in.
const BLOCKS: &[(&str, &str)] = &[
    ("an if", "if flag {\n            {BODY}\n        }"),
    (
        "an else",
        "if !flag { trace = 9 } else {\n            {BODY}\n        }",
    ),
    (
        "a match arm",
        "match mode {\n            .a => {\n            {BODY}\n            }\n            .b => {}\n        }",
    ),
    (
        "an arm of a match on a call that can fail",
        "match risky(1) {\n            v: int => {\n            {BODY}\n            }\n            .low => {}\n            .high => {}\n        }",
    ),
    (
        "an if let",
        "if let m = maybe() {\n            {BODY}\n        }",
    ),
    (
        "a while",
        "var once = true\n        while once {\n            once = false\n            {BODY}\n        }",
    ),
    ("a for", "for n in [7] {\n            {BODY}\n        }"),
];

fn trace_of(src: &str, waits: bool) -> i64 {
    let c = compile(src);
    let mut w = World::new(&c);
    if waits {
        w.call("T.use", &PLAYER).unwrap();
        w.run(200).unwrap();
    } else {
        w.call("T.touch", &[Val::I64(1), Val::I64(2)]).unwrap();
    }
    w.int("T", "trace")
}

/// A `defer` runs when its block ends: after the block's own lines, before the
/// lines that follow the block [IR-F6, call B].
#[test]
fn a_defer_runs_when_its_block_ends() {
    for (what, block) in BLOCKS {
        assert_eq!(
            trace_of(&block_fn(block, false, false), false),
            213,
            "{what}, in a function that does not wait"
        );
    }
}

/// The same in a function that waits after the block: the wait does not lose the
/// defer, and the defer does not wait for the function's end [IR-F6 = W7].
#[test]
fn a_defer_runs_when_its_block_ends_in_a_function_that_waits_later() {
    for (what, block) in BLOCKS {
        assert_eq!(
            trace_of(&block_fn(block, false, true), true),
            213,
            "{what}, with a wait after the block"
        );
    }
}

/// And with a wait inside the block, after the `defer`: the frame keeps the flag,
/// so the defer runs when the block ends after the resume.
#[test]
fn a_defer_is_kept_across_a_wait_in_its_block() {
    for (what, block) in BLOCKS {
        assert_eq!(
            trace_of(&block_fn(block, true, false), true),
            2413,
            "{what}, with a wait inside the block"
        );
    }
}

/// A cancel at a wait inside the block runs the block's defer and nothing after.
#[test]
fn a_cancel_inside_a_block_runs_its_defer() {
    for (what, block) in BLOCKS {
        let src = block_fn(block, true, false);
        let c = compile(&src);
        let mut w = World::new(&c);
        w.call("T.use", &PLAYER).unwrap();
        w.advance(5).unwrap();
        let id = w.tasks[0].id;
        w.cancel(id);
        w.run(10).unwrap();
        assert_eq!(w.int("T", "trace"), 21, "{what}");
    }
}

/// A `defer` in a branch of an `if` used as a value, in a function that doesn't
/// wait and in one that does [IR-F6 c].
#[test]
fn a_defer_in_a_branch_of_a_value_if_runs_when_the_branch_ends() {
    let c = compile(
        "component Counter {
    sync var clicks = 0
    sync var slow_clicks = 0
    var job: Task? = none

    fn plain(c: bool) {
        let x = if c {
            defer { clicks += 100 }
            1
        } else { 2 }
        clicks = (clicks + x) * 2
    }

    fn waits(c: bool) {
        let x = if c {
            defer { slow_clicks += 100 }
            1
        } else { 2 }
        wait 1s
        slow_clicks = (slow_clicks + x) * 2
    }

    on use(by: Player) {
        plain(true)
        job = start waits(true)
    }
}
",
    );
    let mut w = World::new(&c);
    w.call("Counter.use", &PLAYER).unwrap();
    w.run(100).unwrap();
    assert_eq!(w.int("Counter", "clicks"), 202);
    assert_eq!(w.int("Counter", "slow_clicks"), 202);
}

/// A `defer` in a race's arm.
#[test]
fn a_defer_in_a_race_arm_runs_when_the_arm_ends() {
    let c = compile(
        "component T {
    sync var trace = 0
    var running: Task? = none

    fn go() {
        wait first {
            1s => {
                defer { trace = trace * 10 + 1 }
                trace = trace * 10 + 2
            }
            5s => { trace = 9 }
        }
        wait 1s
        trace = trace * 10 + 3
    }

    on use(player: Player) { running = start go() }
}
",
    );
    let mut w = World::new(&c);
    w.call("T.use", &PLAYER).unwrap();
    w.run(200).unwrap();
    assert_eq!(w.int("T", "trace"), 213);
}

/// A `defer` the old count of defers missed, in three places: below the top of a
/// `let`'s value, in a `return`'s value, and inside a `defer` that runs at two
/// exits. Each used to panic the compiler [IR-F7].
#[test]
fn a_defer_anywhere_in_a_body_lowers_and_runs() {
    let c = compile(
        "component Counter {
    sync var clicks = 0
    sync var picked = 0

    fn pick(c: bool) -> int {
        let n = 1 + if c {
            defer { clicks += 1 }
            1
        } else { 2 }
        return n
    }

    fn give(c: bool) -> int {
        return if c {
            defer { clicks += 10 }
            1
        } else { 2 }
    }

    fn tidy(c: bool) {
        defer {
            if clicks > 0 {
                defer { clicks = clicks * 2 }
                clicks += 1
            }
        }
        if c { return }
        clicks += 5
    }

    on use(by: Player) {
        picked = pick(true) * 10 + give(true)
        tidy(true)
        tidy(false)
    }
}
",
    );
    let mut w = World::new(&c);
    w.call("Counter.use", &PLAYER).unwrap();
    assert_eq!(w.int("Counter", "picked"), 21);
    // 11 after the two picks; tidy(true): (11 + 1) * 2 = 24; tidy(false): 29, then
    // (29 + 1) * 2 = 60.
    assert_eq!(w.int("Counter", "clicks"), 60);
}

/// A `defer` straight inside a `defer`'s body runs when the outer body ends, once,
/// at whichever exit runs the outer one [W12a, question 2 of the spec].
#[test]
fn a_defer_inside_a_defer_runs_when_the_outer_body_ends() {
    let c = compile(
        "component Drill {
    sync var cleanups = 0
    sync var presses = 0
    var running: Task? = none

    fn nest() {
        defer {
            defer { cleanups = cleanups * 10 + 1 }
            cleanups = cleanups * 10 + 2
        }
        if presses > 5 { return }
        wait 1s
        cleanups = cleanups * 10 + 3
    }

    on use(player: Player) { running = start nest() }
}
",
    );
    // The early return.
    let mut w = World::new(&c);
    w.set_var("Drill", "presses", &[Val::I64(9)]);
    w.call("Drill.use", &PLAYER).unwrap();
    w.run(100).unwrap();
    assert_eq!(w.int("Drill", "cleanups"), 21);
    // Through the wait to the end.
    let mut w = World::new(&c);
    w.call("Drill.use", &PLAYER).unwrap();
    w.run(100).unwrap();
    assert_eq!(w.int("Drill", "cleanups"), 321);
    // Cancelled at the wait.
    let mut w = World::new(&c);
    w.call("Drill.use", &PLAYER).unwrap();
    w.advance(3).unwrap();
    let id = w.tasks[0].id;
    w.cancel(id);
    w.run(10).unwrap();
    assert_eq!(w.int("Drill", "cleanups"), 21);
}
