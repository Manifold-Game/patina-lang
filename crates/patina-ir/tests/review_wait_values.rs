//! Values across a wait (review findings IR-F2 = W2, IR-F1 = W3, W1): what a function
//! that waits computes, run by the PIR interpreter with the stub task runtime.

mod support;

use crate::support::compile;
use patina_interp::world::{PLAYER, World};

/// `x += f()` where `f` waits adds to `x` as it is when `f` returns [IR-F2].
#[test]
fn a_compound_assignment_from_a_call_that_waits_applies_its_operator() {
    let c = compile(
        "component Drill {
    sync var total = 10
    var local_result = 0
    var running: Task? = none

    fn slow() -> int {
        wait 1s
        return 3
    }

    fn adds() {
        total += slow()
        total -= slow()
        total *= slow()
        var n = 100
        n -= slow()
        local_result = n
    }

    on use(player: Player) {
        running = start adds()
    }
}
",
    );
    let mut w = World::new(&c);
    w.call("Drill.use", &PLAYER).unwrap();
    // The first `slow()` is waiting: nothing is added yet, and what another
    // handler does to `total` meanwhile is kept.
    w.advance(5).unwrap();
    assert_eq!(w.int("Drill", "total"), 10);
    w.set_var("Drill", "total", &[patina_interp::Val::I64(20)]);
    w.advance(15).unwrap();
    assert_eq!(w.int("Drill", "total"), 23, "20 + 3");
    w.advance(20).unwrap();
    assert_eq!(w.int("Drill", "total"), 20, "23 - 3");
    w.run(100).unwrap();
    assert_eq!(w.int("Drill", "total"), 60, "20 * 3");
    assert_eq!(w.int("Drill", "local_result"), 97, "a local too: 100 - 3");
}

/// The overflow check of the operator is kept [IR-F2].
#[test]
fn a_compound_assignment_from_a_call_that_waits_still_faults_on_overflow() {
    let c = compile(
        "component Drill {
    sync var total = 9223372036854775807
    var running: Task? = none
    fn slow() -> int {
        wait 1s
        return 3
    }
    fn adds() {
        total += slow()
    }
    on use(player: Player) {
        running = start adds()
    }
}
",
    );
    let mut w = World::new(&c);
    w.call("Drill.use", &PLAYER).unwrap();
    match w.run(100) {
        Err(patina_interp::Trap::Fault { reason, line }) => {
            assert!(reason.contains("`+` overflowed"), "{reason}");
            assert_eq!(line, 9);
        }
        other => panic!("wanted an overflow fault, got {other:?}"),
    }
}

const MATCH: &str = "enum Oops { big, small }

component Drill {
    sync var stage = 0
    sync var presses = 0
    var running: Task? = none

    fn take(n: int) -> int fails Oops {
        if n > 20 { fail .small }
        if n > 2 { fail .big }
        return n
    }

    fn handle() {
        match take(presses) {
            got: int => {
                wait 1s
                stage = got + 40
            }
            .big => {
                wait 2s
                stage = 100
            }
            .small => { stage = 200 }
        }
    }

    on use(player: Player) {
        running = start handle()
    }
}
";

/// A `match` on a call that can fail, with waits in its arms: the arm for what
/// happened runs, and the success value is bound and kept across the wait
/// [IR-F1].
#[test]
fn a_match_on_a_failing_call_with_waits_runs_the_right_arm() {
    let c = compile(MATCH);
    for (presses, ticks, stage) in [(2, 20, 42), (3, 40, 100), (21, 0, 200)] {
        let mut w = World::new(&c);
        w.set_var("Drill", "presses", &[patina_interp::Val::I64(presses)]);
        w.call("Drill.use", &PLAYER).unwrap();
        let took = w.run(1000).unwrap();
        assert_eq!(w.int("Drill", "stage"), stage, "presses = {presses}");
        assert_eq!(took, ticks, "presses = {presses}: how long it waited");
    }
}

/// The success arm listed last, and an `else` arm [IR-F1].
#[test]
fn a_match_with_waits_and_an_else_arm() {
    let c = compile(
        "enum Oops { big, small }

component Drill {
    sync var stage = 0
    sync var presses = 0
    var running: Task? = none

    fn take(n: int) -> int fails Oops {
        if n > 20 { fail .small }
        if n > 2 { fail .big }
        return n
    }

    fn handle() {
        match take(presses) {
            .big => { stage = 100 }
            got: int => {
                wait 1s
                stage = got + 40
            }
            else => {
                wait 1s
                stage = 300
            }
        }
    }

    on use(player: Player) {
        running = start handle()
    }
}
",
    );
    for (presses, stage) in [(2, 42), (3, 100), (21, 300)] {
        let mut w = World::new(&c);
        w.set_var("Drill", "presses", &[patina_interp::Val::I64(presses)]);
        w.call("Drill.use", &PLAYER).unwrap();
        w.run(1000).unwrap();
        assert_eq!(w.int("Drill", "stage"), stage, "presses = {presses}");
    }
}

/// A local read after a wait only through a field, a length or a struct literal
/// is kept across it [W1].
#[test]
fn a_local_read_only_inside_a_newer_kind_of_expression_is_kept() {
    let c = compile(
        "struct Pair {
    a: int
    b: int
}
component Tester {
    sync var stage = 0
    sync var far = 0m
    sync var kept = 0
    fn go(v: Vec3) {
        let p = Pair(a: 4, b: 5)
        let x = 6
        wait 1s
        stage = p.a + p.b
        far = v.length
        let q = Pair(a: x, b: 1)
        kept = q.a + q.b
    }

}
",
    );
    use patina_interp::Val::F64;
    let mut w = World::new(&c);
    w.start("Tester.go", &[F64(3.0), F64(4.0), F64(0.0)])
        .unwrap();
    w.run(100).unwrap();
    assert_eq!(w.int("Tester", "stage"), 9);
    assert_eq!(w.var("Tester", "far"), vec![F64(5.0)]);
    assert_eq!(w.int("Tester", "kept"), 7);
}

/// A value read only by an `emit` after a wait is kept across it: the wait's frame
/// holds it, so the event carries it, not a zero (the magpie's
/// `emit hid(loot.kind)` after its `wait`, rung 12).
#[test]
fn what_an_emit_reads_after_a_wait_is_kept() {
    let c = compile(
        "component Drill {
    var seen = 5
    var running: Task? = none

    fn counts() {
        let n = seen + 1
        wait 1s
        emit counted(n)
    }

    on use(player: Player) {
        running = start counts()
    }

    event counted(n: int)
}
",
    );
    let mut w = World::new(&c);
    w.call("Drill.use", &PLAYER).unwrap();
    w.run(200).unwrap();
    let counted: Vec<Vec<patina_interp::Val>> =
        w.m.host
            .log
            .iter()
            .filter(|e| e.name == "emit:Drill.counted")
            .map(|e| e.args.clone())
            .collect();
    assert_eq!(counted.len(), 1, "heard once");
    assert_eq!(
        counted[0][1..],
        [patina_interp::Val::I64(6)],
        "it carries the 6 read before the wait"
    );
}
