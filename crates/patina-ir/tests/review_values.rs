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
