//! lang-core-1, item 4: a parameter that takes any number of values (C12), run by
//! the interpreter: given bare, none to many, after other parameters, as a list
//! inside; and `min` and `max` of more than two.

mod support;

use crate::support::compile;
use patina_interp::world::World;

const SRC: &str = "struct Bag {
    base: int

    fn total(values: ..int) -> int {
        var sum = base
        for v in values { sum += v }
        return sum
    }
}

component Sums {
    var got = 0
    var seen = 0

    fn sum(values: ..int) -> int {
        var total = 0
        for v in values { total += v }
        return total
    }

    fn scaled(by: int, values: ..int) -> int {
        var total = 0
        for v in values { total += by * v }
        return total * 1000 + values.count
    }

    fn longest(texts: ..string) -> int {
        var best = 0
        for t in texts { if t == \"three\" { best = 3 } }
        return best
    }

    pub fn go() {
        got = sum(1, 2, 3) + sum() * 7 + sum(40)
        seen = scaled(2, 1, 2, 3) + scaled(5)
        got += 100 * longest(\"one\", \"three\")
        got += 10000 * Bag(base: 5).total(1, 2)
    }

    pub fn extremes() {
        got = min(4, 2, 9, 3) * 100 + max(4, 2, 9, 3)
        seen = round(max(1.5, 0, 2.5) * 10)
    }
}
";

#[test]
fn values_given_bare_are_the_list_inside() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    w.call("Sums.go", &[]).unwrap();
    // 6 + 0 + 40, then "three" is 3, then 5 + 1 + 2.
    assert_eq!(w.int("Sums", "got"), 46 + 300 + 80000);
    // 2 * (1 + 2 + 3) and 3 values, then none at all.
    assert_eq!(w.int("Sums", "seen"), 12003);
}

#[test]
fn min_and_max_take_two_or_more() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    w.call("Sums.extremes", &[]).unwrap();
    assert_eq!(w.int("Sums", "got"), 209);
    assert_eq!(w.int("Sums", "seen"), 25);
}

fn said(src: &str) -> String {
    patina_interp::front::render(src, &crate::support::diagnostics(src))
}

#[test]
fn what_a_parameter_of_any_number_refuses() {
    let src = "component Bad {
    var n = 0
    fn a(values: ..int, last: int) -> int => last
    fn b(values: ..[int]) -> int => 0
    fn c(values: ..int) -> int => values.count
    on use(by: ..Player) {
        n = c(1, values: 2)
        n = c(1, \"two\")
        n = min(1)
    }
    event happened(times: ..int)
}
trait Counts {
    fn count(values: ..int) -> int
}
";
    let got = said(src);
    for w in [
        "3:18 P0319 only the last parameter takes any number of values",
        "4:18 P0319 a parameter that takes any number of values takes them one by one, and a list isn't one",
        "6:16 P0319 only a function of the mod's components and structs takes any number of values",
        "7:18 P0320 `c` takes any number of `values`, given bare: no label",
        "8:18 P0301",
        "9:13 P0218 `min` takes two or more numbers: `min(a, b)`",
        "11:27 P0319 only a function of the mod's components and structs takes any number of values",
        "14:22 P0319 only a function of the mod's components and structs takes any number of values",
    ] {
        assert!(got.contains(w), "{w}\n--\n{got}");
    }
}
