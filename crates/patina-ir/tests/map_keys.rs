//! Rung 13: maps keyed by strings, run by the interpreter. A key is found by its
//! bytes, wherever they were made (`"{quest}/{task}"` built twice is one key);
//! `keys` gives the strings back in the order they were put in.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::World;

const SRC: &str = "component Book {
    var counts: [string: int] = [:]
    var got = 0
    var n = 0
    var there = 0
    var lens = 0
    var sum = 0

    pub fn add(quest: int, task: int, by: int) {
        let key: string = \"q{quest}/t{task}\"
        counts[key] = (counts[key] ?? 0) + by
    }

    pub fn read(quest: int, task: int) {
        got = counts[\"q{quest}/t{task}\"] ?? -1
        if counts.contains(\"q{quest}/t{task}\") { there = 1 } else { there = 0 }
    }

    pub fn drop(quest: int, task: int) {
        got = counts.remove(\"q{quest}/t{task}\") ?? -1
    }

    pub fn tally() {
        n = counts.count
        lens = 0
        for k in counts.keys {
            if k == \"q1/t2\" { lens = lens * 10 + 1 } else { lens = lens * 10 + 2 }
        }
        sum = 0
        for k, v in counts {
            if k == \"q1/t2\" { sum += 100 * v } else { sum += v }
        }
    }
}
";

fn call(w: &mut World, name: &str, args: &[i64]) {
    let vals: Vec<Val> = args.iter().map(|a| Val::I64(*a)).collect();
    w.call(&format!("Book.{name}"), &vals).unwrap();
}

#[test]
fn a_string_key_is_found_by_its_bytes() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    call(&mut w, "add", &[1, 2, 3]);
    call(&mut w, "add", &[1, 2, 4]);
    call(&mut w, "add", &[10, 2, 5]);
    call(&mut w, "read", &[1, 2]);
    assert_eq!(w.int("Book", "got"), 7);
    assert_eq!(w.int("Book", "there"), 1);
    call(&mut w, "read", &[1, 3]);
    assert_eq!(w.int("Book", "got"), -1);
    assert_eq!(w.int("Book", "there"), 0);
    call(&mut w, "tally", &[]);
    assert_eq!(w.int("Book", "n"), 2);
    // `q1/t2` then `q10/t2`, in the order they were put in.
    assert_eq!(w.int("Book", "lens"), 12);
    assert_eq!(w.int("Book", "sum"), 705);
}

#[test]
fn a_string_key_taken_out_is_gone() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    call(&mut w, "add", &[1, 2, 3]);
    call(&mut w, "add", &[2, 2, 4]);
    call(&mut w, "drop", &[1, 2]);
    assert_eq!(w.int("Book", "got"), 3);
    call(&mut w, "drop", &[1, 2]);
    assert_eq!(w.int("Book", "got"), -1);
    call(&mut w, "tally", &[]);
    assert_eq!(w.int("Book", "n"), 1);
    assert_eq!(w.int("Book", "sum"), 4);
}
