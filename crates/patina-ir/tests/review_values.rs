//! A value is what it was when it was worked out (call A; review findings IR-F5,
//! IR-F9, IR-F8), `round` at its edges (IR-F11, call F) and which handle an
//! `if let … with` asks about (IR-F12).

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::{PLAYER, World};

/// A struct local given a new value made from its own fields [IR-F5].
#[test]
fn a_struct_local_reassigned_from_its_own_fields() {
    let c = compile(
        "struct Pair {
    a: int
    b: int
}
struct Trail {
    cur: int
    prev: int
}

component Counter {
    sync var out_a = 0
    sync var out_b = 0
    sync var shifted = 0

    fn swap(x: int, y: int) {
        var p = Pair(a: x, b: y)
        p = Pair(a: p.b, b: p.a)
        out_a = p.a
        out_b = p.b
    }

    fn shift(here: int) -> int {
        var t = Trail(cur: 1, prev: 0)
        t = Trail(cur: here, prev: t.cur)
        return t.prev
    }

    on use(by: Player) {
        swap(3, y: 4)
        shifted = shift(9)
    }
}
",
    );
    let mut w = World::new(&c);
    w.call("Counter.use", &PLAYER).unwrap();
    assert_eq!(
        (w.int("Counter", "out_a"), w.int("Counter", "out_b")),
        (4, 3)
    );
    assert_eq!(w.int("Counter", "shifted"), 1);
}

/// A `var` read on the left of an operator, earlier in a call's arguments, or in an
/// earlier field of a struct literal is not changed by what a later one does
/// [IR-F9].
#[test]
fn a_later_operand_does_not_change_an_earlier_one() {
    let c = compile(
        "struct Pair {
    a: int
    b: int
}

component Counter {
    sync var by_operator = 0
    sync var by_argument = 0
    sync var by_field = 0
    sync var by_var = 0
    sync var state = 1

    fn join(x: int, y: int) -> int {
        return x * 100 + y
    }

    fn alias(c: bool) -> int {
        var a = 1
        let s = a + if c {
            a = 10
            1
        } else { 2 }
        return s
    }

    fn argument(c: bool) -> int {
        var a = 1
        return join(a, y: if c {
            a = 10
            5
        } else { 6 })
    }

    fn field(c: bool) -> int {
        var a = 1
        let p = Pair(a: a, b: if c {
            a = 10
            7
        } else { 8 })
        return p.a * 100 + p.b
    }

    fn component_var(c: bool) -> int {
        let s = state + if c {
            state = 10
            1
        } else { 2 }
        return s
    }

    on use(by: Player) {
        by_operator = alias(true)
        by_argument = argument(true)
        by_field = field(true)
        by_var = component_var(true)
    }
}
",
    );
    let mut w = World::new(&c);
    w.call("Counter.use", &PLAYER).unwrap();
    assert_eq!(w.int("Counter", "by_operator"), 2);
    assert_eq!(w.int("Counter", "by_argument"), 105);
    assert_eq!(w.int("Counter", "by_field"), 107);
    assert_eq!(w.int("Counter", "by_var"), 2, "a component var already did");
}

/// `for x in [a, b]` works every item out once, before the first pass [IR-F8,
/// call A].
#[test]
fn a_loops_items_are_worked_out_before_its_first_pass() {
    let c = compile(
        "component Counter {
    sync var clicks = 0
    sync var seen = 1
    var job: Task? = none

    fn bump() -> int {
        clicks += 1
        return clicks
    }

    fn calls() {
        for n in [bump(), bump()] {
            clicks = clicks * 10
        }
    }

    fn reads() {
        for n in [clicks, clicks + 1] {
            clicks += n
        }
    }

    fn waits() {
        for n in [seen, seen + 1, 7] {
            seen = seen * 10 + n
            wait 1s
        }
    }

    on use(by: Player) {
        job = start waits()
    }
}
",
    );
    let mut w = World::new(&c);
    w.call("Counter.calls", &[]).unwrap();
    assert_eq!(
        w.int("Counter", "clicks"),
        200,
        "both calls, then two passes"
    );
    w.set_var("Counter", "clicks", &[Val::I64(5)]);
    w.call("Counter.reads", &[]).unwrap();
    assert_eq!(w.int("Counter", "clicks"), 16, "5 + 5 + 6");
    // The items are kept across the waits in the loop's body.
    w.call("Counter.use", &PLAYER).unwrap();
    w.run(200).unwrap();
    assert_eq!(w.int("Counter", "seen"), 1127, "the items were 1, 2 and 7");
}

/// `round` takes halves away from zero for every float, exactly [IR-F11, call F].
#[test]
fn round_is_exact_at_its_edges() {
    let c = compile(
        "component Counter {
    fn nearest(x: float) -> int {
        return round(x)
    }
}
",
    );
    let mut w = World::new(&c);
    let mut round = |x: f64| w.call("Counter.nearest", &[Val::F64(x)]).unwrap()[0].i64();
    // The largest float below a half: adding 0.5 to it rounds to 1.0.
    assert_eq!(round(0.499_999_999_999_999_94), 0);
    assert_eq!(round(-0.499_999_999_999_999_94), 0);
    assert_eq!((round(0.5), round(-0.5)), (1, -1));
    assert_eq!((round(1.5), round(-1.5)), (2, -2));
    assert_eq!((round(2.5), round(-2.5)), (3, -3));
    assert_eq!(
        (round(2.4), round(-2.4), round(2.6), round(-2.6)),
        (2, -2, 3, -3)
    );
    assert_eq!(
        (round(0.0), round(-0.0), round(7.0), round(-7.0)),
        (0, 0, 7, -7)
    );
    // From 2^52 every float is whole: adding 0.5 to an odd one rounds up to the
    // next even one.
    assert_eq!(round(4_503_599_627_370_497.0), 4_503_599_627_370_497);
    assert_eq!(round(-4_503_599_627_370_497.0), -4_503_599_627_370_497);
    assert_eq!(round(9_007_199_254_740_991.0), 9_007_199_254_740_991);
    assert_eq!(round(4_503_599_627_370_495.5), 4_503_599_627_370_496);
}

/// `if let p: Player with C` asks whether the player's body carries `C`: the
/// handle it then calls on, not the player's peer [IR-F12].
#[test]
fn if_let_with_a_component_asks_about_the_players_body() {
    let c = compile(
        "component Counter {
    sync var clicks = 0

    pub fn bump() {
        clicks += 1
    }

    fn who(p: Player) -> Player? {
        return p
    }

    on use(by: Player) {
        if let p: Player with Counter = who(by) {
            p.Counter.bump()
        }
    }
}
",
    );
    let mut w = World::new(&c);
    w.call("Counter.use", &PLAYER).unwrap();
    let body = PLAYER[3];
    let asked: Vec<_> =
        w.m.host
            .log
            .iter()
            .filter(|e| e.name == "patina.has.Counter")
            .collect();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].args, vec![body], "the body's handle");
    let called: Vec<_> =
        w.m.host
            .log
            .iter()
            .filter(|e| e.name == "patina.remote.Counter.bump")
            .collect();
    assert_eq!(called[0].args[0], body, "and the call is on the same");
    assert_eq!(w.int("Counter", "clicks"), 1);
}
