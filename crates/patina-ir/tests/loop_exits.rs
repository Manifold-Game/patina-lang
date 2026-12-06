//! `break` and `continue` [M8], run by the interpreter: out of the loop, or on to its
//! next turn, from each kind of loop; a range's count still goes up after a
//! `continue`; the `defer`s of the body run on the way out; `?? continue` and
//! `?? break` are ways out too.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::World;

const SRC: &str = "component Loops {
    var total = 0
    var log = 0

    on use(user: Entity) {
        total = 0
    }

    // 1 + 3 + 5 + 7: the evens are skipped, and the loop ends past 7.
    pub fn odd_sums() {
        for i in 1..20 {
            if i % 2 == 0 { continue }
            if i > 7 { break }
            total += i
        }
    }

    // Each item but the second, written out.
    pub fn listed() {
        for n in [10, 20, 30] {
            if n == 20 { continue }
            total += n
        }
    }

    // A `while` left from inside, and one whose count is the body's own.
    pub fn until_big() {
        var n = 1
        while true {
            n *= 2
            if n > 100 { break }
        }
        total = n
    }

    // The body's `defer` runs on every way out of a turn: 2 turns go on, the
    // third leaves.
    pub fn deferred() {
        for i in 1..10 {
            defer { log += 1 }
            if i < 3 { continue }
            break
        }
    }

    // `?? continue` and `?? break` over a value that might be none.
    pub fn picked() {
        for i in 1..10 {
            let v = half(i) ?? continue
            let w = small(v) ?? break
            total += w
        }
    }

    // Loops inside loops: each way out is its own loop's.
    pub fn nested() {
        for a in 1..3 {
            for b in 1..3 {
                if b == 2 { continue }
                if a == 3 { break }
                total += 10 * a + b
            }
        }
    }

    fn half(n: int) -> int? {
        if n % 2 == 1 { return none }
        return n div 2
    }

    fn small(n: int) -> int? {
        if n > 3 { return none }
        return n
    }
}
";

fn run(name: &str) -> (i64, i64) {
    let c = compile(SRC);
    let q = format!("Loops.{name}");
    let params: Vec<Val> = c.body(&q).lowered.function.params[3..]
        .iter()
        .map(|t| Val::zero(*t))
        .collect();
    let mut w = World::new(&c);
    w.call(&q, &params).unwrap();
    (w.int("Loops", "total"), w.int("Loops", "log"))
}

#[test]
fn a_range_goes_on_and_ends() {
    assert_eq!(run("odd_sums").0, 1 + 3 + 5 + 7);
}

#[test]
fn a_list_written_out_goes_on() {
    assert_eq!(run("listed").0, 40);
}

#[test]
fn a_while_ends_from_inside() {
    assert_eq!(run("until_big").0, 128);
}

#[test]
fn the_bodys_defers_run_on_the_way_out() {
    assert_eq!(run("deferred").1, 3);
}

#[test]
fn the_ways_out_of_or_else() {
    // i = 2, 4, 6: halves 1, 2, 3; i = 8: half 4 is too big, and the loop ends.
    assert_eq!(run("picked").0, 1 + 2 + 3);
}

#[test]
fn each_way_out_is_its_own_loops() {
    // (1, 1), (1, 3), (2, 1), (2, 3): b = 2 goes on; at a = 3 the inner loop ends
    // at once, and the outer one with its last turn.
    assert_eq!(run("nested").0, 11 + 13 + 21 + 23);
}

/// A loop with no way out is lowered as it always was: no label, no block around
/// its body.
#[test]
fn a_loop_with_no_way_out_is_as_it_was() {
    let c = compile(
        "component Plain {
    var total = 0
    pub fn sum() {
        for i in 1..3 {
            total += i
        }
    }
    pub fn go_on() {
        for i in 1..3 {
            if i == 2 { continue }
            total += i
        }
    }
}
",
    );
    let blocks = |name: &str| {
        let text = patina_ir::print::function(&c.body(name).lowered.function);
        text.matches("block").count()
    };
    // The plain loop: the block around its loop. The one that goes on: that, and
    // the block around its body.
    assert_eq!(blocks("Plain.sum") + 1, blocks("Plain.go_on"));
}
