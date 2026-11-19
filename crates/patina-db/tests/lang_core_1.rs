//! lang-core-1: the five decided core features, compiled. Each mod is built from
//! strings through every stage against Manifold's real host bundle and its linked
//! module run on a scripted host (`patina_interp::scripted`). Fails without an
//! engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

fn seen(n: i64) -> Vec<u8> {
    Bytes::default().int(n).done()
}

/// One `use` of `component` on entity 4, from entity 5, its part `local` starting
/// at `start`: the part after.
fn used(src: &str, component: &str, local: &str, start: Vec<u8>) -> Vec<u8> {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", src)]));
    let mut h = Scripted::new();
    h.parts.insert((4, part(local)), start);
    let mut run = Run::new(&linked, h);
    run.dispatch(component, "use", (4, 40), (5, 50)).unwrap();
    run.host().parts[&(4, part(local))].clone()
}

// ---- 1. `match` in full (C18) -----------------------------------------------------

const MATCHES: &str = "enum Speed { slow, fast }
enum Inner { inner(x: int, y: int), empty }
enum Move {
    go(speed: Speed, steps: int)
    wrap(inside: Inner, tag: string)
    stop
}

component Matches {
    var out = 0

    fn make(n: int) -> Move {
        if n == 0 { return .go(.fast, steps: 3) }
        if n == 1 { return .wrap(.inner(4, y: 5), tag: \"a\") }
        return .stop
    }

    fn walk(n: int) -> int => match make(n) {
        .go(.fast, 3) => 1
        .go(_, steps) where steps > 5 => 2
        .go(_, _) => 3
        .wrap(.inner(x, 5), \"a\") => 10 + x
        .wrap(_, _) => 4
        .stop => 5
    }

    fn word(n: int) -> int => match n {
        0 => 100
        -1 => 200
        big where big > 9 => big
        else => 0
    }

    fn flag(b: bool) -> int => match b {
        true => 1000
        false => 2000
    }

    on use(other) {
        out = walk(0) + walk(1) + walk(2) + word(0) + word(-1) + word(40) + word(3) + flag(out == 0)
    }
}
";

#[test]
fn a_match_in_full_runs_compiled() {
    let Some(_) = backend() else { return };
    // 1 + 14 + 5 + 100 + 200 + 40 + 0 + 1000
    assert_eq!(used(MATCHES, "Matches", "matches", seen(0)), seen(1360));
}

// ---- 2. struct fields with defaults (A4) ------------------------------------------

/// The element defaults part `local` declares: each collection var's name and its
/// records' starting bytes.
fn element_defaults(decls: &patina_host::Value, local: &str) -> Vec<(String, Vec<u8>)> {
    for manifest in items(at(decls, "server")) {
        for c in items(at(manifest, "components")) {
            if text(at(c, "local_id")) == local {
                return items(at(c, "element_defaults"))
                    .iter()
                    .map(|e| {
                        let bytes = match at(e, "value") {
                            patina_host::Value::Bytes(b) => b.clone(),
                            patina_host::Value::List(l) => {
                                l.iter().map(|x| uint(x) as u8).collect()
                            }
                            other => panic!("bytes wanted: {other:?}"),
                        };
                        (text(at(e, "path")).to_string(), bytes)
                    })
                    .collect();
            }
        }
    }
    panic!("no part `{local}` declared");
}

const OFFERS: &str = "enum Kind { plain, rare }
struct Spot {
    x: float = 1.5
    y: float
}
struct Offer {
    price: int
    featured: bool = true
    tries: int = -3
    kind: Kind = .rare
    at: Spot
}
struct Bare {
    n: int
}

component Shop {
    var offers: [int: Offer] = [:]
    var spot: Spot? = none
    var bare: [int: Bare] = [:]
    var plain: [int: int] = [:]
    var count = 0

    on use(other) {
        count += 1
    }
}
";

/// A struct's written defaults reach the engine as the starting record of every
/// map and optional var that holds one, so a field added to such a record starts
/// at its default after a reload or an older save, not at its kind's zero. A
/// collection whose records have no default declares none.
#[test]
fn struct_defaults_are_the_records_element_defaults() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("shop.pta", OFFERS)]));
    let decls = declared(&backend, &linked);
    let got = element_defaults(&decls, "shop");
    let spot = Bytes::default().float(1.5).float(0.0).done();
    // `{ key: 0, value: Offer { price: 0, featured: true, tries: -3, kind: .rare,
    // at: Spot { x: 1.5, y: 0 } } }`.
    let mut offer = Bytes::default()
        .int(0)
        .int(0)
        .byte(1)
        .int(-3)
        .uint(1)
        .done();
    offer.extend(&spot);
    assert_eq!(
        got,
        [("offers".to_string(), offer), ("spot".to_string(), spot)],
        "only the vars whose records hold a default"
    );
}

// ---- 3. ranges (T4) and closures --------------------------------------------------

const RANGES: &str = "component Ranges {
    var out = 0
    var limit = 4

    fn small(x: int) -> bool => x < limit

    on use(other) {
        for i in 0 until 10 step 3 { out += i }
        for i in 5 down_to 1 { out += 100 * i }
        let r = -2..2
        for i in r { out += 10000 }
        if 7 in 0..10 step 7 { out += 1000000 }
        if 1.5s in 1s until 2s { out += 10000000 }
        var xs: [int] = []
        for i in 0 until 6 { xs.add(i) }
        let low = x => x < limit
        out += 100000000 * (xs.count(low) + xs.count(small))
    }
}
";

#[test]
fn ranges_and_kept_closures_run_compiled() {
    let Some(_) = backend() else { return };
    // 0+3+6+9, 100*(5+4+3+2+1), 5 * 10000, 7 in, 1.5s in, (4 + 4) * 10^8.
    let want = 18 + 1500 + 50000 + 1000000 + 10000000 + 800000000;
    let start = Bytes::default().int(0).int(4).done();
    let after = Bytes::default().int(want).int(4).done();
    assert_eq!(used(RANGES, "Ranges", "ranges", start), after);
}

// ---- 4. a parameter of any number of values (C12) ---------------------------------

const VARIADIC: &str = "component Sums {
    var out = 0

    fn sum(values: ..int) -> int {
        var total = 0
        for v in values { total += v }
        return total
    }

    fn scaled(by: int, values: ..int) -> int => by * sum(values.count, 1)

    on use(other) {
        out = sum(1, 2, 3, 4) + 100 * sum() + 1000 * scaled(2, 7, 7, 7) + 100000 * min(5, 3, 8)
    }
}
";

#[test]
fn values_given_bare_run_compiled() {
    let Some(_) = backend() else { return };
    // 10, 0, 2 * (3 + 1), 3.
    assert_eq!(
        used(VARIADIC, "Sums", "sums", seen(0)),
        seen(10 + 8000 + 300000)
    );
}
