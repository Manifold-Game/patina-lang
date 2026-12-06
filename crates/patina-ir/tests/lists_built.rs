//! Rung 13: a list a run builds, run by the interpreter. `var out: [T] = []`
//! starts with no rows, `out.add(x)` writes `x` after the rows it has, and the list
//! is a value like any other: returned, looped over and counted.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::World;

const SRC: &str = "struct Pair {
    a: int
    b: int
}

component Book {
    var total = 0
    var rows = 0
    var last = 0

    fn pairs(n: int) -> [Pair] {
        var out: [Pair] = []
        var i = 0
        while i < n {
            if i % 2 == 0 { out.add(Pair(a: i, b: i * 10)) }
            i += 1
        }
        return out
    }

    pub fn sum(n: int) {
        let got = pairs(n)
        rows = got.count
        total = 0
        for p in got {
            total += p.a + p.b
            last = p.b
        }
    }

    pub fn none() {
        let got: [Pair] = []
        rows = got.count
    }
}
";

fn call(w: &mut World, name: &str, args: &[i64]) {
    let vals: Vec<Val> = args.iter().map(|a| Val::I64(*a)).collect();
    w.call(&format!("Book.{name}"), &vals).unwrap();
}

#[test]
fn a_list_built_by_a_run_keeps_its_rows_in_order() {
    let c = compile(SRC);
    for (n, rows, total, last) in [(0, 0, 0, 0), (1, 1, 0, 0), (5, 3, 66, 40), (8, 4, 132, 60)] {
        let mut w = World::new(&c);
        call(&mut w, "sum", &[n]);
        assert_eq!(w.int("Book", "rows"), rows, "rows of {n}");
        assert_eq!(w.int("Book", "total"), total, "total of {n}");
        assert_eq!(w.int("Book", "last"), last, "last of {n}");
    }
}

#[test]
fn an_empty_list_has_no_rows() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    call(&mut w, "none", &[]);
    assert_eq!(w.int("Book", "rows"), 0);
}
