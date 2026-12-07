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

actor Sums {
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
