//! lang-core-1, item 3: ranges (T4), run by the interpreter against an oracle in
//! `i128`, both ends of the ints included: `for` over `until`, `down_to`, `step`
//! and a range a local holds; `in`; `random(in:)` over every form.

use patina_interp::Val;
use patina_interp::front::compile;
use patina_interp::world::World;

const SRC: &str = "component R {
    var n = 0
    var first = 0
    var last = 0
    var yes = false
    var drawn = 0
    var drawn_t = 0s

    fn see(i: int) {
        if n == 0 { first = i }
        last = i
        n += 1
    }

    pub fn count(kind: int, a: int, b: int, s: int) {
        n = 0
        if kind == 0 { for i in a..b step s { see(i) } }
        if kind == 1 { for i in a until b step s { see(i) } }
        if kind == 2 { for i in a down_to b step s { see(i) } }
        if kind == 3 {
            let r = a until b
            for i in r { see(i) }
        }
        if kind == 4 { for i in a down_to b { see(i) } }
        if kind == 5 { for i in a until b { see(i) } }
    }

    pub fn inside(kind: int, x: int, a: int, b: int, s: int) {
        if kind == 0 { yes = x in a..b step s }
        if kind == 1 { yes = x in a until b step s }
        if kind == 2 { yes = x in a down_to b step s }
        if kind == 3 { yes = x in a..b }
    }

    pub fn draw(kind: int, a: int, b: int, s: int) {
        if kind == 0 { drawn = random(in: a..b step s) }
        if kind == 1 { drawn = random(in: a until b) }
        if kind == 2 { drawn = random(in: a down_to b step s) }
        if kind == 3 { drawn_t = random(in: 1s..3s) }
        if kind == 4 { drawn_t = random(in: 0..3s) }
        if kind == 5 { drawn_t = random(in: 1s until 3s) }
    }

    pub fn floats(x: time) {
        yes = x in 1s until 3s
        if x in 0..1s { yes = !yes }
    }
}
";

const EDGES: [i64; 11] = [
    i64::MIN,
    i64::MIN + 1,
    i64::MIN + 2,
    -5,
    -1,
    0,
    1,
    5,
    i64::MAX - 2,
    i64::MAX - 1,
    i64::MAX,
];
const STEPS: [i64; 6] = [1, 2, 3, 1 << 61, i64::MAX - 1, i64::MAX];

/// What a range holds, in order: `(kind, a, b, s)` as in `count`.
fn oracle(kind: i64, a: i64, b: i64, s: i64) -> Option<Vec<i128>> {
    let (a, b, s) = (a as i128, b as i128, s as i128);
    let (start, end, step) = match kind {
        0 => (a, b, s),
        1 => (a, b - 1, s),
        2 => (a, b, -s),
        3 | 5 => (a, b - 1, 1),
        4 => (a, b, -1),
        _ => unreachable!(),
    };
    let n = if step > 0 {
        if start > end {
            0
        } else {
            (end - start) / step + 1
        }
    } else if start < end {
        0
    } else {
        (start - end) / -step + 1
    };
    if n > 2_000 {
        return None;
    }
    Some((0..n).map(|k| start + k * step).collect())
}

#[test]
fn a_for_over_every_range_counts_what_it_holds() {
    let c = compile(SRC);
    let mut tried = 0;
    for kind in 0..6 {
        for a in EDGES {
            for b in EDGES {
                for s in STEPS {
                    if matches!(kind, 3 | 4 | 5) && s != 1 {
                        continue;
                    }
                    let Some(want) = oracle(kind, a, b, s) else {
                        continue;
                    };
                    let mut w = World::new(&c);
                    w.call(
                        "R.count",
                        &[Val::I64(kind), Val::I64(a), Val::I64(b), Val::I64(s)],
                    )
                    .unwrap_or_else(|t| panic!("count({kind}, {a}, {b}, {s}): {t:?}"));
                    let got = (w.int("R", "n"), w.int("R", "first"), w.int("R", "last"));
                    let expect = (
                        want.len() as i64,
                        want.first().map_or(0, |x| *x as i64),
                        want.last().map_or(0, |x| *x as i64),
                    );
                    assert_eq!(got, expect, "count({kind}, {a}, {b}, {s})");
                    tried += 1;
                }
            }
        }
    }
    assert!(tried > 300, "{tried}");
}

#[test]
fn in_asks_whether_a_value_is_in_a_range() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    let xs = [
        i64::MIN,
        i64::MIN + 1,
        -6,
        -5,
        -4,
        -1,
        0,
        1,
        4,
        5,
        6,
        i64::MAX - 1,
        i64::MAX,
    ];
    for kind in 0..4 {
        for a in EDGES {
            for b in EDGES {
                for s in STEPS {
                    if kind == 3 && s != 1 {
                        continue;
                    }
                    for x in xs {
                        let (lo, hi, base, step) = match kind {
                            0 | 3 => (
                                a as i128,
                                b as i128,
                                a as i128,
                                if kind == 3 { 1 } else { s as i128 },
                            ),
                            1 => (a as i128, b as i128 - 1, a as i128, s as i128),
                            _ => (b as i128, a as i128, a as i128, s as i128),
                        };
                        let x128 = x as i128;
                        let want = lo <= x128 && x128 <= hi && (x128 - base).rem_euclid(step) == 0;
                        w.call(
                            "R.inside",
                            &[
                                Val::I64(kind),
                                Val::I64(x),
                                Val::I64(a),
                                Val::I64(b),
                                Val::I64(s),
                            ],
                        )
                        .unwrap();
                        assert_eq!(
                            w.var("R", "yes")[0].i32() != 0,
                            want,
                            "inside({kind}, {x}, {a}, {b}, {s})"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_float_range_says_whether_its_high_end_is_in() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    // `x in 1s until 3s`, then flipped when `x in 0..1s`.
    for (x, want) in [
        (0.5, true),
        (1.0, false),
        (2.9, true),
        (3.0, false),
        (4.0, false),
        (-0.1, false),
    ] {
        w.call("R.floats", &[Val::F64(x)]).unwrap();
        assert_eq!(w.var("R", "yes")[0].i32() != 0, want, "floats({x})");
    }
}

#[test]
fn random_draws_from_every_range() {
    let c = compile(SRC);
    // `(kind, a, b, s)`, the draw the world gives, and the value: a step of one
    // draws the value; any other step draws how many steps from the first.
    for (args, draw, want) in [
        ([0, 0, 100, 10], 3, 30),
        ([0, 0, 100, 1], 42, 42),
        ([1, 5, 8, 1], 7, 7),
        ([2, 10, 0, 3], 2, 4),
        ([2, 10, 0, 1], 0, 0),
        ([0, i64::MIN, i64::MAX, 1 << 62], 3, 1 << 62),
        ([2, i64::MAX, i64::MIN, 1 << 62], 3, -(1 << 62) - 1),
    ] {
        let mut w = World::new(&c);
        w.m.host.cell.draws.push_back(draw);
        let vals: Vec<Val> = args.iter().map(|a| Val::I64(*a)).collect();
        w.call("R.draw", &vals).unwrap();
        assert_eq!(w.int("R", "drawn"), want, "draw{args:?} given {draw}");
    }
    // An empty range fails the run.
    let mut w = World::new(&c);
    let empty = w.call(
        "R.draw",
        &[Val::I64(1), Val::I64(5), Val::I64(5), Val::I64(1)],
    );
    assert!(empty.is_err(), "{empty:?}");
    // Floats: a draw of how far along, in 2^53ths.
    let one = 1i64 << 53;
    for (kind, draw, want) in [
        (3, 0, 1.0),
        (3, one, 3.0),
        (3, one / 2, 2.0),
        (4, one / 3, 1.0),
        (5, 0, 1.0),
        (5, one - 2, 3.0 - 4.0 / one as f64),
        // `1 + 2 * (1 - 2^-53)` rounds to 3, which `until` leaves out: the low
        // end instead, one draw in 2^53.
        (5, one - 1, 1.0),
    ] {
        let mut w = World::new(&c);
        w.m.host.cell.draws.push_back(draw);
        w.call(
            "R.draw",
            &[Val::I64(kind), Val::I64(0), Val::I64(0), Val::I64(0)],
        )
        .unwrap();
        let got = w.var("R", "drawn_t")[0].f64();
        assert!(
            (got - want).abs() < 1e-12,
            "draw({kind}) given {draw}: {got}"
        );
    }
    // `until`: the high end is never drawn.
    let mut w = World::new(&c);
    w.m.host.cell.draws.push_back(one);
    assert!(
        w.call(
            "R.draw",
            &[Val::I64(5), Val::I64(0), Val::I64(0), Val::I64(0)]
        )
        .is_err(),
        "2^53 is past the draw `until` asks for"
    );
}

fn said(src: &str) -> String {
    patina_interp::front::render(src, &patina_interp::front::diagnostics(src))
}

/// What the checker says of ranges it can't take [T4].
#[test]
fn what_a_range_refuses() {
    let src = "component Bad {
    var t = 0s
    fn f(x: int) {
        let a = 0..10 step 0
        let b = 1.5..2.5 step 1
        let c = 3s down_to 1s
        let d = x in 3
        let e = true..false
        let g = 1..2s
        let h = 1s..2s
        for i in h { t += 1s }
        let k = x step 2
        let s = \"{a}\"
        let same = a == a
    }
}
";
    let got = said(src);
    for w in [
        "4:28 P0921 a range's step is above 0",
        "5:17 P0921 `step` counts whole numbers, and this range is of floats",
        "6:17 P0921 `down_to` counts whole numbers, and this range is of times",
        "7:22 P0921 `in` asks whether a value is in a range, and this is an int",
        "8:17 P0921 a range counts ints, floats or quantities, and this is a bool",
        "9:20 P0921 a range's ends are of one type, and these are an int and a time",
        "11:18 P0921 `for` counts whole numbers, and this is a range of times",
        "12:19 P0921 `step` goes after a range written out",
    ] {
        assert!(got.contains(w), "{w}\n--\n{got}");
    }
    // A range is no text and has no `==` (no rule says what either would be).
    assert!(got.contains("13:"), "{got}");
    assert!(got.contains("14:"), "{got}");
}

const KEPT: &str = "component Kept {
    var total = 0
    pub fn go(a: int, b: int) {
        let r = a down_to b step 2
        wait 1s
        for i in r { total += i }
        if 3 in r { total += 1000 }
    }
}
";

/// A range a local holds is kept across a `wait`, as any local is.
#[test]
fn a_range_is_kept_across_a_wait() {
    let c = compile(KEPT);
    let mut w = World::new(&c);
    w.start("Kept.go", &[Val::I64(9), Val::I64(0)]).unwrap();
    assert_eq!(w.int("Kept", "total"), 0);
    w.advance(40).unwrap();
    // 9 + 7 + 5 + 3 + 1, and 3 is in it.
    assert_eq!(w.int("Kept", "total"), 1025);
}

// ---- closures anywhere a function value fits (lang-core-1) -------------------------

const CLOSURES: &str = "component Pick {
    var n = 0
    var limit = 10

    fn small(x: int) -> bool => x < limit

    pub fn count() {
        var xs: [int] = []
        xs.add(5)
        xs.add(50)
        xs.add(500)
        let low = x => x < limit
        n = xs.count(low)
        limit = 100
        n += 10 * xs.count(low)
        n += 100 * xs.count(small)
        if xs.any(low) { n += 1000 }
    }
}
";

/// A closure kept in a `let` is used where a list function takes one, as often as
/// wanted, reading the names it uses when it runs; a function of the component
/// that takes one value is named where a closure goes.
#[test]
fn a_kept_closure_and_a_named_function_fit_where_a_closure_does() {
    let c = compile(CLOSURES);
    let mut w = World::new(&c);
    w.call("Pick.count", &[]).unwrap();
    // 1 below 10; then 2 below 100, by the closure and by `small`; and any.
    assert_eq!(w.int("Pick", "n"), 1 + 20 + 200 + 1000);
}

#[test]
fn what_a_kept_closure_refuses() {
    let src = "component Bad {
    var n = 0
    fn two(a: int, b: int) -> bool => a < b
    fn f() {
        let xs = world.all(Bad)
        var c = x => x
        let d = x => x.Bad.n > n
        let e = d
        n = xs.count(two)
        let w = x => wait_a_bit()
        n = xs.count(w)
        n = xs.count(w)
    }
    fn wait_a_bit() -> bool {
        wait 1s
        return true
    }
}
";
    let got = said(src);
    for w in [
        "6:13 P0914 a closure is kept in a `let`, with no type written",
        "8:17 P0914 `d` is a closure: it is given where a list function takes one",
        "9:22 P0916 `count` gives each item alone, and `two` takes 2 values",
    ] {
        assert!(got.contains(w), "{w}\n--\n{got}");
    }
    // The wait inside `w` is said once, at its first use.
    assert_eq!(got.matches("can't `wait`").count(), 1, "{got}");
}
