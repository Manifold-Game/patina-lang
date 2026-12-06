//! lang-core-2, stage 4: maps as values [A5], run by the interpreter. A map in a
//! local, copied (a copy keeps its own entries), changed through a `var`
//! (`m[k] = v`, `m.remove(k)`, `m[k, or: d] += v`), asked (`m[k]`, `m[k, or: d]`,
//! `contains`, `count`, `keys`, `values`), looped over, passed, given back, in a
//! struct's field, a list's item and another map's value; enum cases as keys.
//! Against an oracle in Rust that keeps entries in the order they were added.

mod support;

use crate::support::compile;
use patina_interp::world::World;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

/// A map that keeps entries in the order they were added; setting a key that is
/// there keeps its place.
#[derive(Clone, Default)]
struct Ordered(Vec<(i64, i64)>);

impl Ordered {
    fn get(&self, k: i64) -> Option<i64> {
        self.0.iter().find(|(x, _)| *x == k).map(|(_, v)| *v)
    }

    fn put(&mut self, k: i64, v: i64) {
        match self.0.iter_mut().find(|(x, _)| *x == k) {
            Some(e) => e.1 = v,
            None => self.0.push((k, v)),
        }
    }

    fn remove(&mut self, k: i64) -> Option<i64> {
        let at = self.0.iter().position(|(x, _)| *x == k)?;
        Some(self.0.remove(at).1)
    }

    fn checksum(&self) -> i64 {
        self.0.iter().fold(7i64, |s, (k, v)| {
            (s * 31 + k * 1000 + v).rem_euclid(1_000_000_007)
        })
    }
}

const CHECKSUM: &str = "    fn checksum(m: [int: int]) -> int {
        var s = 7
        for k, v in m {
            s = (s * 31 + k * 1000 + v) % 1000000007
            if s < 0 { s += 1000000007 }
        }
        return s
    }
";

fn run(src: &str, names: &[&str]) -> Vec<i64> {
    let c = compile(src);
    let mut w = World::new(&c);
    w.call("M.go", &[]).unwrap();
    names.iter().map(|n| w.int("M", n)).collect()
}

/// A script of changes and reads on a map and on copies of it, written as Patina
/// and done again on [`Ordered`]: each map's entries in order, and every read.
#[test]
fn a_map_and_its_copies_match_an_ordered_map() {
    for seed in 1..=6u64 {
        let mut rng = Lcg(seed * 31);
        let mut maps = vec![Ordered::default()];
        let mut read = 0i64;
        let mut body = String::from("        var m0: [int: int] = [:]\n");
        for _ in 0..160 {
            let which = rng.below(maps.len() as u64) as usize;
            // More keys than eight, so lookups go through the index too.
            let k = rng.below(24) as i64;
            let v = rng.below(90) as i64;
            match rng.below(8) {
                0..=2 => {
                    body += &format!("        m{which}[{k}] = {v}\n");
                    maps[which].put(k, v);
                }
                3 => {
                    body += &format!("        if let r = m{which}.remove({k}) {{ read += r }}\n");
                    if let Some(r) = maps[which].remove(k) {
                        read += r;
                    }
                }
                4 => {
                    body += &format!("        m{which}[{k}, or: 1] += {v}\n");
                    let now = maps[which].get(k).unwrap_or(1);
                    maps[which].put(k, now + v);
                }
                5 if maps.len() < 4 => {
                    let new = maps.len();
                    body += &format!("        var m{new} = m{which}\n");
                    maps.push(maps[which].clone());
                }
                6 => {
                    body += &format!(
                        "        read = (read * 3 + (m{which}[{k}] ?? 5) + m{which}[{k}, or: 2] + m{which}.count) % 1000000\n"
                    );
                    let got = maps[which].get(k);
                    read = (read * 3
                        + got.unwrap_or(5)
                        + got.unwrap_or(2)
                        + maps[which].0.len() as i64)
                        % 1_000_000;
                }
                _ => {
                    body += &format!("        if m{which}.contains({k}) {{ read += 1 }}\n");
                    if maps[which].get(k).is_some() {
                        read += 1;
                    }
                }
            }
        }
        let mut vars = String::new();
        let mut sums = String::new();
        let mut names = vec!["read"];
        let all = ["s0", "s1", "s2", "s3"];
        for (i, name) in all.iter().enumerate().take(maps.len()) {
            vars += &format!("    var {name} = 0\n");
            sums += &format!("        {name} = checksum(m{i})\n");
            names.push(name);
        }
        let src = format!(
            "component M {{
    var read = 0
{vars}
{CHECKSUM}
    pub fn go() {{
{body}{sums}    }}
}}
"
        );
        let got = run(&src, &names);
        let mut want = vec![read];
        want.extend(maps.iter().map(Ordered::checksum));
        assert_eq!(got, want, "seed {seed}");
    }
}

const VALUES: &str = "enum Side { left, right, up }

struct Book {
    name: string
    counts: [string: int]
}

component M {
    var sides = 0
    var nested = 0
    var books = 0
    var listed = 0
    var passed = 0
    var looped = 0

    fn bump(m: [string: int], key: string) -> [string: int] {
        var mine = m
        mine[key, or: 0] += 1
        return mine
    }

    pub fn go() {
        var by: [Side: int] = [:]
        by[.left] = 1
        by[Side.up, or: 10] += 5
        by[.left, or: 0] += 2
        sides = (by[.left] ?? 0) * 100 + (by[.up] ?? 0) * 10 + by[.right, or: 7] + by.count * 1000

        var outer: [string: [int: int]] = [:]
        var inner = outer[\"a\"] ?? [:]
        inner[1] = 2
        inner[3] = 4
        outer[\"a\"] = inner
        inner[5] = 6
        outer[\"b\"] = inner
        nested = (outer[\"a\"] ?? [:]).count * 10 + (outer[\"b\"] ?? [:]).count

        var counts: [string: int] = [:]
        counts[\"x\"] = 3
        let book = Book(name: \"tally\", counts: counts)
        counts[\"y\"] = 4
        books = book.counts.count * 10 + counts.count + (book.counts[\"x\"] ?? 0) * 100

        let maps = [counts, book.counts]
        listed = (maps[0] ?? [:]).count * 10 + (maps[1] ?? [:]).count

        let bumped = bump(counts, key: \"x\")
        passed = bumped[\"x\", or: 0] * 10 + counts[\"x\", or: 0]

        var copy = counts
        for k, v in counts {
            copy[\"{k}{k}\"] = v
            looped += v
        }
        looped = looped * 10 + copy.count + counts.keys.count * 100 + counts.values.count * 1000
    }
}
";

/// Maps as values: enum keys, a map in another's value, in a struct's field, in a
/// list, passed and given back, and looped over while a copy changes.
#[test]
fn maps_are_values() {
    let got = run(
        VALUES,
        &["sides", "nested", "books", "listed", "passed", "looped"],
    );
    // left 3, up 15, right none (7), two entries.
    assert_eq!(got[0], 300 + 150 + 7 + 2000, "enum keys");
    // `a` holds 1 and 3; `b` holds 1, 3 and 5: the copy put in `a` kept its two.
    assert_eq!(got[1], 23, "a map in another's value");
    // The book's copy holds x; `counts` x and y.
    assert_eq!(got[2], 10 + 2 + 300, "a map in a struct's field");
    assert_eq!(got[3], 21, "maps in a list");
    // The function's copy is bumped; `counts` keeps its 3.
    assert_eq!(got[4], 43, "passed and given back");
    // 3 + 4, the copy has four entries, two keys and two values.
    assert_eq!(
        got[5],
        70 + 4 + 200 + 2000,
        "looped over while a copy changes"
    );
}

fn said(src: &str) -> String {
    patina_interp::front::render(src, &crate::support::diagnostics(src))
}

/// What a map as a value refuses, in words.
#[test]
fn what_map_values_refuse() {
    let cases = [
        (
            "var m: [int: int] = [:]\n        m[1] += 1",
            "`+=` through a key needs a default for a missing key",
        ),
        (
            "let m: [int: int] = [:]\n        m[1] = 2",
            "putting an entry in changes a map kept in a `var`",
        ),
        // A map written out with entries is built (lang-core-4); one of floats isn't.
        (
            "let m = [1.5: 2]",
            "a map's keys are ints, strings, players, entities, enum cases, teams or item ids",
        ),
        ("let m = [:]", "`[:]` is an empty map"),
        (
            "var m: [float: int] = [:]",
            "a map's keys are ints, strings, players, entities, enum cases, teams or item ids",
        ),
        (
            "var m: [int: string] = [:]\n        m[1, or: \"a\"] += \"b\"",
            "`+=` works on numbers",
        ),
    ];
    for (body, words) in cases {
        let src = format!(
            "component M {{
    var n = 0

    pub fn go() {{
        {body}
    }}
}}
"
        );
        let out = said(&src);
        assert!(out.contains(words), "`{body}` says {words:?}:\n{out}");
    }
}

// ---- stage 5: maps across a wait and into a task ------------------------------------

use patina_interp::world::PLAYER;

const HELD: &str = "enum Side { left, right }

component Hold {
    var got = 0
    var running: Task? = none

    fn later(m: [string: int]) {
        var by: [Side: [int]] = [:]
        by[.left] = [1, 2]
        by[.right] = [3]
        var mine = m
        wait 1s
        mine[\"z\", or: 0] += 100
        got = mine[\"a\", or: 0] + mine[\"z\", or: 0] * 10 + mine.count * 10000
        got += (by[.left] ?? []).count * 100000 + (by[.right] ?? []).count * 1000000
        for k in mine.keys {
            wait 0.1s
            got += mine[k, or: 0] * 0
        }
    }

    on use(player: Player) {
        var m: [string: int] = [:]
        m[\"a\"] = 7
        m[\"b\"] = 8
        running = start later(m)
    }
}
";

/// A map a task is started with, and maps made before a wait (an enum's keys, list
/// values), kept with the paused call and read again as they were; a loop over a
/// map's keys may wait.
#[test]
fn maps_cross_a_wait_and_start_a_task() {
    let c = compile(HELD);
    let mut w = World::new(&c);
    w.call("Hold.use", &PLAYER).unwrap();
    w.run(400).unwrap();
    // a 7, z 100, three entries, two lists of 2 and 1.
    assert_eq!(w.int("Hold", "got"), 7 + 1000 + 30000 + 200000 + 1000000);
}

/// A loop over a map can't wait inside it: loop over its keys.
#[test]
fn a_loop_over_a_map_that_waits_is_refused() {
    let src = "component Hunt {
    var n = 0

    fn chase() {
        var m: [int: int] = [:]
        for k, v in m {
            wait 1s
            n += v
        }
    }
}
";
    let out = said(src);
    assert!(
        out.contains("loop over its keys, `for k in m.keys { … m[k] … }`"),
        "{out}"
    );
}

/// A list or a map read or changed after a wait only through its name (`add`,
/// `insert`, `m[k]`, `m[k] = v`) is kept by the paused call: the liveness reads the
/// local those name (found while building stage 5: the map came back empty).
#[test]
fn a_local_named_only_by_its_changes_is_kept_across_a_wait() {
    let cases = [
        (
            "var by: [int: int] = [:]\n        by[3] = 5\n        wait 1s\n        got = by[3] ?? 9",
            5,
        ),
        (
            "var by: [Side: int] = [:]\n        by[.left] = 5\n        wait 1s\n        got = by[.left] ?? 9",
            5,
        ),
        (
            "var xs = [1, 2]\n        wait 1s\n        xs.add(3)\n        got = xs.count",
            3,
        ),
        (
            "var xs = [1, 2]\n        wait 1s\n        xs.insert(3, at: 0)\n        got = xs.count",
            3,
        ),
        (
            "var by: [int: int] = [:]\n        by[3] = 5\n        wait 1s\n        by[4] = 6\n        got = by.count",
            2,
        ),
    ];
    for (body, want) in cases {
        let src = format!(
            "enum Side {{ left, right }}

component Hold {{
    var got = 0
    var running: Task? = none

    fn later() {{
        {body}
    }}

    on use(player: Player) {{
        running = start later()
    }}
}}
"
        );
        let c = compile(&src);
        let mut w = World::new(&c);
        w.call("Hold.use", &PLAYER).unwrap();
        w.run(400).unwrap();
        assert_eq!(w.int("Hold", "got"), want, "{body}");
    }
}
