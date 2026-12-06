//! Maps [A5], run by the interpreter: entries put in, read, replaced and taken out
//! by key; `count`, `keys` and `values` in the order the entries were put in; a
//! loop over the map reads it as it was when the loop began; and `count(test)` on
//! a list. The checker's words for what a map is not are at the end.

mod support;

use crate::support::{compile, diagnostics};
use patina_interp::Val;
use patina_interp::world::World;
use patina_syntax::LineIndex;

const SRC: &str = "struct Listing {
    seller: int
    price: int
    sold: bool
}

component House {
    var listings: [int: Listing] = [:]
    var scores: [int: int] = [:]
    var next = 1
    var got = 0
    var n = 0
    var sum = 0
    var order = 0
    var seen = 0

    pub fn list(seller: int, price: int) {
        listings[next] = Listing(seller: seller, price: price, sold: false)
        next += 1
    }

    pub fn price_of(id: int) {
        if let l = listings[id] {
            got = l.price
        } else {
            got = -1
        }
    }

    pub fn reprice(id: int, price: int) {
        if let l = listings[id] {
            listings[id] = Listing(seller: l.seller, price: price, sold: l.sold)
        }
    }

    pub fn delist(id: int) {
        if let l = listings.remove(id) {
            got = l.seller
        } else {
            got = -1
        }
    }

    pub fn tally() {
        n = listings.count
        sum = 0
        order = 0
        for id, l in listings {
            sum += l.price
            order = order * 10 + id
        }
    }

    pub fn by_keys() {
        order = 0
        for id in listings.keys {
            order = order * 10 + id
        }
        sum = 0
        for l in listings.values {
            sum += l.price
        }
        n = listings.values.count(l => l.price > 10)
    }

    pub fn clear_while_looping() {
        seen = 0
        for id, l in listings {
            listings.remove(id)
            seen += 1
        }
        n = listings.count
    }

    pub fn fill(k: int) {
        for i in 1..k {
            scores[i] = i
        }
        n = scores.count
    }

    pub fn bump_all() {
        sum = 0
        for k, v in scores {
            scores[k] = v + 1
            sum += v
        }
        got = scores[1] ?? 0
    }

    pub fn score(k: int) {
        scores[k] = (scores[k] ?? 0) + 1
        got = scores[k] ?? 0
        if scores.contains(k + 1) { seen = 1 } else { seen = 0 }
    }
}
";

fn call(w: &mut World, name: &str, args: &[i64]) {
    let vals: Vec<Val> = args.iter().map(|a| Val::I64(*a)).collect();
    w.call(&format!("House.{name}"), &vals).unwrap();
}

#[test]
fn an_entry_is_read_by_its_key() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    call(&mut w, "list", &[7, 30]);
    call(&mut w, "list", &[8, 5]);
    call(&mut w, "price_of", &[1]);
    assert_eq!(w.int("House", "got"), 30);
    call(&mut w, "price_of", &[2]);
    assert_eq!(w.int("House", "got"), 5);
    call(&mut w, "price_of", &[3]);
    assert_eq!(w.int("House", "got"), -1, "no entry is none");
}

#[test]
fn an_entry_set_again_keeps_its_place() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    for (s, p) in [(7, 30), (8, 5), (9, 12)] {
        call(&mut w, "list", &[s, p]);
    }
    call(&mut w, "reprice", &[1, 40]);
    call(&mut w, "tally", &[]);
    assert_eq!(w.int("House", "n"), 3, "replaced, not added");
    assert_eq!(w.int("House", "sum"), 57);
    assert_eq!(w.int("House", "order"), 123, "in the order put in");
}

#[test]
fn an_entry_taken_out_is_gone_and_the_rest_keep_their_order() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    for (s, p) in [(7, 30), (8, 5), (9, 12)] {
        call(&mut w, "list", &[s, p]);
    }
    call(&mut w, "delist", &[2]);
    assert_eq!(w.int("House", "got"), 8, "remove gives the entry");
    call(&mut w, "delist", &[2]);
    assert_eq!(w.int("House", "got"), -1, "and it is gone");
    call(&mut w, "tally", &[]);
    assert_eq!(w.int("House", "n"), 2);
    assert_eq!(w.int("House", "order"), 13);
    call(&mut w, "list", &[4, 1]);
    call(&mut w, "tally", &[]);
    assert_eq!(
        w.int("House", "order"),
        134,
        "a new entry goes after the others"
    );
}

#[test]
fn keys_and_values_are_lists() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    for (s, p) in [(7, 30), (8, 5), (9, 12)] {
        call(&mut w, "list", &[s, p]);
    }
    call(&mut w, "by_keys", &[]);
    assert_eq!(w.int("House", "order"), 123);
    assert_eq!(w.int("House", "sum"), 47);
    assert_eq!(w.int("House", "n"), 2, "`count(test)` counts the yeses");
}

#[test]
fn a_loop_reads_the_map_it_began_with() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    for (s, p) in [(7, 30), (8, 5), (9, 12)] {
        call(&mut w, "list", &[s, p]);
    }
    call(&mut w, "clear_while_looping", &[]);
    assert_eq!(
        w.int("House", "seen"),
        3,
        "every entry, though each was taken out"
    );
    assert_eq!(w.int("House", "n"), 0);
}

#[test]
fn a_map_of_ints() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    call(&mut w, "score", &[4]);
    assert_eq!(w.int("House", "got"), 1);
    call(&mut w, "score", &[4]);
    assert_eq!(w.int("House", "got"), 2);
    call(&mut w, "score", &[5]);
    assert_eq!(w.int("House", "got"), 1);
    call(&mut w, "score", &[4]);
    assert_eq!(w.int("House", "seen"), 1, "5 is in");
    assert_eq!(w.int("House", "got"), 3);
}

#[test]
fn a_run_that_adds_many_entries_copies_its_rows_rarely() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    let before = w.m.host.heap;
    call(&mut w, "fill", &[1000]);
    assert_eq!(w.int("House", "n"), 1000);
    // A thousand rows of sixteen bytes: copied each time they double, a few times
    // their size in all; copied at each change, eight megabytes.
    let grew = w.m.host.heap - before;
    assert!(grew < 100_000, "the run took {grew} bytes");
}

#[test]
fn a_loop_that_changes_every_entry_reads_what_it_began_with() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    call(&mut w, "fill", &[3]);
    call(&mut w, "bump_all", &[]);
    assert_eq!(w.int("House", "sum"), 6, "1 + 2 + 3, as they were");
    assert_eq!(w.int("House", "got"), 2);
    call(&mut w, "bump_all", &[]);
    assert_eq!(w.int("House", "sum"), 9);
    assert_eq!(w.int("House", "got"), 3);
}

/// The checker's errors for `src`, as (code, line, message).
fn errors(src: &str) -> Vec<(&'static str, u32, String)> {
    let index = LineIndex::new(src);
    diagnostics(src)
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            (
                d.code,
                index.line_col(d.range.start).line,
                d.message.clone(),
            )
        })
        .collect()
}

#[test]
fn what_a_map_is_not() {
    let e = errors(
        "component M {
    var a: [float: int] = [:]
    var b: [int: int] = [1: 2]
    var c: [int: int] = [:]
    pub fn f() {
        let d = c
        c[1] += 2
        let x = c.first
        for k in c { }
    }
}
",
    );
    let codes: Vec<(&str, u32)> = e.iter().map(|(c, l, _)| (*c, *l)).collect();
    assert_eq!(
        codes,
        [
            ("P0920", 2),
            ("P0920", 3),
            // `let d = c`: a map is a value since lang-core-2 (stage 4).
            ("P0920", 7),
            ("P0205", 8),
            ("P0920", 9),
        ],
        "{e:#?}"
    );
    assert_eq!(
        e[0].2,
        "a map's keys are ints, strings, players, entities, enum cases, teams or item ids in this compiler, and this is a float"
    );
    assert_eq!(e[1].2, "a map starts empty in this compiler: `[:]`");
    assert_eq!(
        e[2].2,
        "`+=` through a key needs a default for a missing key"
    );
    assert_eq!(e[3].2, "a map has no `first` in this compiler");
    assert_eq!(e[4].2, "a loop over a map names its key and its value");
}
