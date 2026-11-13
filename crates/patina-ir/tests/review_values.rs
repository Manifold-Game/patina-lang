//! A value is what it was when it was worked out (call A; review findings IR-F5,
//! IR-F9, IR-F8), `round` at its edges (IR-F11, call F) and which handle an
//! `if let … with` asks about (IR-F12).

use patina_interp::front::compile;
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
