//! Rung 13: `where` on a match arm, run by the interpreter. An arm is taken when its
//! case matches and its condition holds; otherwise the next arm is tried, so a case
//! can have a guarded arm and a plain one after it, and `else` takes the rest.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::World;

const SRC: &str = "enum Seen { picked(kind: int, amount: int), killed(victim: int), other }

component Book {
    var got = 0
    var arm = 0

    fn seen(n: int, kind: int, amount: int) -> Seen {
        if n == 0 { return .picked(kind, amount: amount) }
        if n == 1 { return .killed(kind) }
        return .other
    }

    pub fn count(n: int, kind: int, amount: int, item: int) {
        got = match seen(n, kind: kind, amount: amount) {
            .picked(k, amount) where k == item => amount
            .killed(v) where v == item => 1
            else => 0
        }
    }

    pub fn first(n: int, kind: int, amount: int) {
        match seen(n, kind: kind, amount: amount) {
            .picked(_, a) where a > 10 => { arm = 1 }
            .picked(_, _) => { arm = 2 }
            .killed(_) => { arm = 3 }
            else => { arm = 4 }
        }
    }
}
";

fn call(w: &mut World, name: &str, args: &[i64]) {
    let vals: Vec<Val> = args.iter().map(|a| Val::I64(*a)).collect();
    w.call(&format!("Book.{name}"), &vals).unwrap();
}

#[test]
fn an_arm_is_taken_when_its_condition_holds() {
    let c = compile(SRC);
    for (args, want) in [
        ([0, 7, 16, 7], 16),
        ([0, 8, 16, 7], 0),
        ([1, 7, 0, 7], 1),
        ([1, 9, 0, 7], 0),
        ([2, 7, 3, 7], 0),
    ] {
        let mut w = World::new(&c);
        call(&mut w, "count", &args);
        assert_eq!(w.int("Book", "got"), want, "count{args:?}");
    }
}

#[test]
fn an_arm_whose_condition_fails_goes_on_to_the_next() {
    let c = compile(SRC);
    for (args, want) in [
        ([0, 1, 11], 1),
        ([0, 1, 10], 2),
        ([1, 1, 0], 3),
        ([2, 1, 0], 4),
    ] {
        let mut w = World::new(&c);
        call(&mut w, "first", &args);
        assert_eq!(w.int("Book", "arm"), want, "first{args:?}");
    }
}
