//! lang-core-2, stage 1: lists as values in a run [T3], run by the interpreter.
//! A list written out anywhere, read by its place (`xs[i]`, a `T?`), changed
//! (`xs[i] = v`, `xs[i] += v`, `insert(v, at:)`, `remove(at:)`), put in order
//! (`sort_by`, stable) and made from another (`map`); a copy keeps its own items.
//! Each against an oracle in Rust.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::World;

/// A small generator of numbers, the same on every machine.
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

const MOD: i64 = 1_000_000_007;

fn checksum(xs: &[i64]) -> i64 {
    xs.iter().fold(7, |s, x| (s * 31 + x).rem_euclid(MOD))
}

/// Patina's version of [`checksum`], a function of the component.
const CHECKSUM: &str = "    fn checksum(xs: [int]) -> int {
        var s = 7
        for x in xs {
            s = (s * 31 + x) % 1000000007
            if s < 0 { s += 1000000007 }
        }
        return s
    }
";

/// `L.f` run once, then the ints in `L`'s vars `names`.
fn run(src: &str, f: &str, names: &[&str]) -> Vec<i64> {
    let c = compile(src);
    let mut w = World::new(&c);
    w.call(&format!("L.{f}"), &[]).unwrap();
    names.iter().map(|n| w.int("L", n)).collect()
}

/// A script of changes and reads, written as Patina and done again on a `Vec`: the
/// list's items at the end and the reads along the way agree.
#[test]
fn changes_by_place_match_a_vec() {
    for seed in 1..=6u64 {
        let mut rng = Lcg(seed);
        let mut xs: Vec<i64> = vec![3, 1, 4];
        let (mut read, mut removed) = (0i64, 0i64);
        let mut body = String::new();
        for _ in 0..120 {
            let len = xs.len() as u64;
            let v = rng.below(50) as i64;
            match rng.below(7) {
                0 => {
                    body += &format!("        xs.add({v})\n");
                    xs.push(v);
                }
                1 => {
                    let i = rng.below(len + 1);
                    body += &format!("        xs.insert({v}, at: {i})\n");
                    xs.insert(i as usize, v);
                }
                2 => {
                    // Sometimes outside: nothing is taken out.
                    let i = rng.below(len + 2) as i64 - 1;
                    body += &format!("        if let r = xs.remove(at: {i}) {{ removed += r }}\n");
                    if i >= 0 && (i as usize) < xs.len() {
                        removed += xs.remove(i as usize);
                    }
                }
                3 if len > 0 => {
                    let i = rng.below(len);
                    body += &format!("        xs[{i}] = {v}\n");
                    xs[i as usize] = v;
                }
                4 if len > 0 => {
                    let i = rng.below(len);
                    body += &format!("        xs[{i}] += {v}\n");
                    xs[i as usize] += v;
                }
                _ => {
                    let i = rng.below(len + 3) as i64 - 1;
                    body += &format!("        read = read * 3 + (xs[{i}] ?? 5)\n");
                    let got = if i >= 0 && (i as usize) < xs.len() {
                        xs[i as usize]
                    } else {
                        5
                    };
                    read = (read * 3 + got) % 1_000_000;
                    body += "        read = read % 1000000\n";
                }
            }
        }
        let src = format!(
            "component L {{
    var sum = 0
    var count = 0
    var read = 0
    var removed = 0

{CHECKSUM}
    pub fn go() {{
        var xs = [3, 1, 4]
{body}        sum = checksum(xs)
        count = xs.count
    }}
}}
"
        );
        let got = run(&src, "go", &["count", "sum", "read", "removed"]);
        assert_eq!(
            got,
            [xs.len() as i64, checksum(&xs), read, removed],
            "seed {seed}: {xs:?}"
        );
    }
}

/// `sort_by` keeps the order of items whose keys are equal, as Rust's stable sort.
#[test]
fn sort_by_is_stable_and_matches_rust() {
    for seed in 1..=5u64 {
        let mut rng = Lcg(seed * 977);
        let n = 1 + rng.below(70) as usize;
        let xs: Vec<i64> = (0..n).map(|_| rng.below(200) as i64 - 100).collect();
        let written: Vec<String> = xs.iter().map(i64::to_string).collect();
        let mut by_tens = xs.clone();
        by_tens.sort_by_key(|x| x.div_euclid(10));
        let mut down = xs.clone();
        down.sort_by_key(|x| -x);
        let src = format!(
            "component L {{
    var tens = 0
    var down = 0
    var same = 0

{CHECKSUM}
    pub fn go() {{
        let xs = [{}]
        tens = checksum(xs.sort_by(x => x div 10))
        down = checksum(xs.sort_by(x => -x))
        same = checksum(xs)
    }}
}}
",
            written.join(", ")
        );
        let got = run(&src, "go", &["tens", "down", "same"]);
        assert_eq!(
            got,
            [checksum(&by_tens), checksum(&down), checksum(&xs)],
            "seed {seed}: by tens, down, and the list sorted is a new one"
        );
    }
}

const ORDERS: &str = "struct Fruit {
    name: string
    weight: float
    stock: int
}

component L {
    var by_name = 0
    var by_weight = 0
    var squares = 0
    var firsts = 0

    fn digits(xs: [int]) -> int {
        var s = 0
        for x in xs { s = s * 10 + x }
        return s
    }

    pub fn go() {
        let fruit = [
            Fruit(name: \"pear\", weight: 2.5, stock: 1),
            Fruit(name: \"apple\", weight: -1.0, stock: 2),
            Fruit(name: \"fig\", weight: 7.0, stock: 3),
            Fruit(name: \"apple pie\", weight: 2.5, stock: 4),
            Fruit(name: \"Banana\", weight: 0.5, stock: 5),
        ]
        by_name = digits(fruit.sort_by(f => f.name).map(f => f.stock))
        by_weight = digits(fruit.sort_by(f => f.weight).map(f => f.stock))
        squares = digits([1, 2, 3].map(x => x * x))
        let names = fruit.map(f => f.name)
        firsts = (names[0] ?? \"\").length * 10 + (names[4] ?? \"\").length
    }
}
";

/// Strings in the order of their bytes ("Banana" first, a string before one it
/// starts), floats by size, structs by a field, and `map`.
#[test]
fn sort_by_strings_floats_and_map() {
    let got = run(ORDERS, "go", &["by_name", "by_weight", "squares", "firsts"]);
    // By name: Banana 5, apple 2, apple pie 4, fig 3, pear 1. By weight: -1.0 apple
    // 2, 0.5 Banana 5, 2.5 pear 1, 2.5 apple pie 4, 7.0 fig 3.
    assert_eq!(got, [52431, 25143, 149, 46]);
}

const COPIES: &str = "struct Pair {
    a: int
    b: int
}

component L {
    var a_sum = 0
    var b_sum = 0
    var pairs = 0
    var none_read = 0

{CHECKSUM}
    pub fn go() {
        var a = [1, 2, 3]
        var b = a
        a[0] = 9
        a.add(4)
        b.insert(7, at: 0)
        a_sum = checksum(a)
        b_sum = checksum(b)
        var ps = [Pair(a: 1, b: 2), Pair(a: 3, b: 4)]
        let before = ps
        ps[1] = Pair(a: 5, b: 6)
        let first = ps[0] ?? Pair(a: 0, b: 0)
        let second = ps[1] ?? Pair(a: 0, b: 0)
        let old = before[1] ?? Pair(a: 0, b: 0)
        pairs = first.a * 1000 + second.b * 100 + old.b * 10 + ps.count
        let gone = Pair(a: -1, b: 0)
        if (ps[2] ?? gone).a == -1 { none_read += 1 }
        if (ps[-1] ?? gone).a == -1 { none_read += 1 }
        var empty: [int] = []
        if let x = empty.remove(at: 0) { none_read += x }
    }
}
";

/// Lists are values: changing one leaves a copy alone, structs included; a place
/// outside a list reads none.
#[test]
fn a_copy_keeps_its_own_items() {
    let got = run(
        &COPIES.replace("{CHECKSUM}", CHECKSUM),
        "go",
        &["a_sum", "b_sum", "pairs", "none_read"],
    );
    assert_eq!(
        got,
        [
            checksum(&[9, 2, 3, 4]),
            checksum(&[7, 1, 2, 3]),
            1000 + 600 + 40 + 2,
            2
        ]
    );
}

/// A place outside the list fails the run when it is set, and at `insert`.
#[test]
fn a_set_outside_the_list_fails_the_run() {
    for line in [
        "xs[3] = 1",
        "xs[-1] = 1",
        "xs.insert(1, at: 4)",
        "xs[5] += 2",
    ] {
        let src = format!(
            "component L {{
    var n = 0

    pub fn go() {{
        var xs = [1, 2, 3]
        {line}
        n = xs.count
    }}
}}
"
        );
        let c = compile(&src);
        let mut w = World::new(&c);
        let got = w.call("L.go", &[] as &[Val]);
        assert!(got.is_err(), "`{line}` fails the run");
        assert_eq!(w.int("L", "n"), 0, "`{line}`: nothing after it runs");
    }
}

fn said(src: &str) -> String {
    patina_interp::front::render(src, &crate::support::diagnostics(src))
}

/// What the list changes refuse, in words.
#[test]
fn what_list_changes_refuse() {
    let cases = [
        (
            "let xs = []",
            "an empty list says what it holds where it is kept",
        ),
        (
            "let xs = [1, 2]\n        xs[0] = 3",
            "`xs` can't change: only a `var` can",
        ),
        (
            "var xs = [1, 2]\n        xs.insert(3)",
            "`insert` takes as in `queue.insert(player, at: 0)`",
        ),
        (
            "var xs = [1, 2]\n        xs.remove(1)",
            "`remove` takes as in `queue.remove(at: 0)`",
        ),
        (
            "let xs = [true, false]\n        let s = xs.sort_by(x => x)",
            "`sort_by` needs something it can put in order",
        ),
        ("var xs = [true]\n        xs[0] += 1", "works on numbers"),
        (
            "let xs = [1, 2]\n        let y = xs[0, 1]",
            "a list takes one index",
        ),
    ];
    for (body, words) in cases {
        let src = format!(
            "component L {{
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

// ---- stage 3: lists across a wait and into a task ----------------------------------

use patina_interp::world::PLAYER;

const HELD: &str = "struct Pair {
    a: int
    b: string
}

component Hold {
    var got = 0
    var sum = 0
    var turns = 0
    var running: Task? = none

    fn later(xs: [int], names: [string]) {
        var ys = xs
        ys.add(100)
        let grid = [[1, 2], [3]]
        let pairs = [Pair(a: 4, b: \"four\"), Pair(a: 5, b: \"five\")]
        wait 1s
        for n in names { got += n.length }
        got += grid.count * 1000 + (grid[0] ?? []).count * 100
        for p in pairs { got += p.a * 10000 + p.b.length * 100000 }
        for y in ys {
            wait 0.1s
            sum = sum * 7 + y
            turns += 1
        }
    }

    on use(player: Player) {
        running = start later([1, 2, 3], names: [\"ab\", \"cde\"])
    }
}
";

/// A list a task is started with, lists made before a wait, and a `for` over a list
/// whose body waits: each kept with the paused call and read again as it was.
#[test]
fn lists_cross_a_wait_and_start_a_task() {
    let c = compile(HELD);
    let mut w = World::new(&c);
    w.call("Hold.use", &PLAYER).unwrap();
    w.run(400).unwrap();
    // 2 + 3, then 2 rows and 2 in the first, then 4 + 5 and four and five.
    assert_eq!(w.int("Hold", "got"), 5 + 2000 + 200 + 90000 + 800000);
    let want = [1i64, 2, 3, 100].iter().fold(0, |s, y| s * 7 + y);
    assert_eq!(w.int("Hold", "sum"), want);
    assert_eq!(w.int("Hold", "turns"), 4);
}

/// A paused call keeps at most 16 KiB: one whose lists hold more fails at the wait,
/// in words.
#[test]
fn a_list_too_large_to_keep_fails_at_the_wait() {
    let c = compile(
        "component Big {
    var n = 0
    var running: Task? = none

    fn later() {
        var s = \"0123456789\"
        s = \"{s}{s}{s}{s}{s}{s}{s}{s}{s}{s}\"
        var xs: [string] = []
        for i in 0 until 200 { xs.add(s) }
        wait 1s
        n = xs.count
    }

    on use(player: Player) {
        running = start later()
    }
}
",
    );
    let mut w = World::new(&c);
    let got = w
        .call("Big.use", &PLAYER)
        .and_then(|_| w.run(100).map(|_| ()));
    let said = format!("{got:?}");
    assert!(said.contains("16 KiB"), "{said}");
    assert_eq!(w.int("Big", "n"), 0);
}

/// A loop over a list of entities can't wait inside it: one gone while it waits
/// would move the items after it (PROVISIONAL, lang-core-2).
#[test]
fn a_loop_over_entities_that_waits_is_refused() {
    let src = "component Hunt {
    var n = 0

    fn chase() {
        let foes = world.all(Hunt)
        for f in foes {
            wait 1s
            n += 1
        }
    }
}
";
    let out = said(src);
    assert!(
        out.contains("a loop over a list of entities can't `wait` inside it"),
        "{out}"
    );
}

/// A string kept across a wait reads back whole. Found on main while building
/// stage 3: the frame wrote a string's length as postcard does (a plain varint)
/// and read it unzigzagged, so a kept string came back at half its length or less.
#[test]
fn a_string_kept_across_a_wait_reads_back_whole() {
    let c = compile(
        "component Words {
    var got = 0
    var running: Task? = none

    fn later(word: string) {
        let long = \"abcdefghijklmnopqrstuvwxyz0123456789abcdefghijklmnopqrstuvwxyz0123456789\"
        wait 1s
        got = word.length * 1000 + long.length
    }

    on use(player: Player) {
        running = start later(\"abcde\")
    }
}
",
    );
    let mut w = World::new(&c);
    w.call("Words.use", &PLAYER).unwrap();
    w.run(100).unwrap();
    assert_eq!(w.int("Words", "got"), 5072);
}

/// A copy of a list is cheap: copying shares the rows, and only a change makes new
/// ones (copy-on-write) [T3]. A run that copies a list of a thousand ints a hundred
/// times takes no more of the heap than one that copies it never; a run that changes
/// each copy takes a list's rows for each.
#[test]
fn a_copy_shares_its_rows_until_it_changes() {
    let c = compile(
        "component L {
    var total = 0

    fn made() -> [int] {
        var xs: [int] = []
        for i in 0 until 1000 { xs.add(i) }
        return xs
    }

    pub fn none() {
        let xs = made()
        total = xs[999] ?? 0
    }

    pub fn copies() {
        let xs = made()
        var kept: [int] = []
        for i in 0 until 100 {
            let ys = xs
            kept = ys
            total += ys[i] ?? 0
        }
        total += kept.count
    }

    pub fn changes() {
        let xs = made()
        for i in 0 until 100 {
            var ys = xs
            ys[0] = i
            total += ys[0] ?? 0
        }
    }
}
",
    );
    // The heap a call of `L.f` takes, in bytes (the run's bump allocator, which frees
    // nothing), and the total it left.
    let used = |f: &str| {
        let mut w = World::new(&c);
        let before = w.m.host.heap;
        w.call(&format!("L.{f}"), &[]).unwrap();
        (i64::from(w.m.host.heap - before), w.int("L", "total"))
    };
    let (none, last) = used("none");
    let (copies, sum) = used("copies");
    let (changes, firsts) = used("changes");
    eprintln!("heap: none {none}, copies {copies}, changes {changes}");
    assert_eq!(last, 999);
    assert_eq!(
        sum,
        (0..100).sum::<i64>() + 1000,
        "each copy reads its rows"
    );
    assert_eq!(
        firsts,
        (0..100).sum::<i64>(),
        "each change is its copy's own"
    );
    assert!(none >= 8 * 1000, "the list's rows: {none}");
    assert_eq!(copies, none, "a hundred copies take nothing more");
    assert!(
        changes >= none + 100 * 8 * 1000,
        "each changed copy has rows of its own: {changes} against {none}"
    );
}
