//! The rest of block areas (B6; dec:1645-1648): an `Area` and a `BlockPos` kept in a
//! var, `==` on two of them, and `contains`, `cells` and `bounds` on an `Area`. Each
//! mod is built from strings against Manifold's real host bundle and its linked
//! module run on a scripted host (`patina_interp::scripted`). Fails without an
//! engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// The codes of a build's errors (each said, should a test fail).
fn errors(src: &str) -> Vec<&'static str> {
    let backend = backend().expect("an engine");
    build(&backend, &[("mod.pta", src)])
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            eprintln!("{}: {}", d.code, d.message);
            d.code
        })
        .collect()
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

/// A `BlockPos?` that is there, as the engine keeps it: whether, then each axis.
fn some_pos(b: Bytes, p: [i64; 3]) -> Bytes {
    b.byte(1).int(p[0]).int(p[1]).int(p[2])
}

/// An `Area?` that is a box, as the engine keeps it: whether, its case (`box` is the
/// first), then its corners.
fn some_box(b: Bytes, from: [i64; 3], to: [i64; 3]) -> Bytes {
    let b = b.byte(1).uint(0);
    let b = b.int(from[0]).int(from[1]).int(from[2]);
    b.int(to[0]).int(to[1]).int(to[2])
}

// ---- 1. an `Area` and a `BlockPos` kept in a var ----------------------------------

const KEEPER: &str = "component Plot {
    var out = 0
    var corner: BlockPos? = none
    var zone: Area? = none

    on use(other) {
        if let c = corner {
            out += c.y
            corner = c.above
        }
        if let z = zone {
            match z {
                .box(from, to) => {
                    out += 100 * (to.x - from.x)
                    zone = .box(from.east, to: to.above)
                }
                else => { return }
            }
        }
    }
}
";

#[test]
fn an_area_and_a_place_are_kept_in_vars() {
    assert_eq!(errors(KEEPER), Vec::<&str>::new());
    // Read back as they were kept, and kept again as they were changed.
    let start = some_box(
        some_pos(Bytes::default().int(0), [1, 2, 3]),
        [-4, 5, 6],
        [7, 8, -9],
    );
    let after = some_box(
        some_pos(Bytes::default().int(1102), [1, 3, 3]),
        [-3, 5, 6],
        [7, 9, -9],
    );
    assert_eq!(used(KEEPER, "Plot", "plot", start.done()), after.done());
    // None of either: nothing read, nothing kept.
    let none = Bytes::default().int(0).byte(0).byte(0).done();
    assert_eq!(used(KEEPER, "Plot", "plot", none.clone()), none);
}

/// The same change keeps any enum whose cases carry plain values or places.
const PHASES: &str = "enum Phase {
    idle
    running(left: int, at: Vec3)
}

component Clock {
    var phase: Phase? = none

    on use(other) {
        if let p = phase {
            match p {
                .running(left, at) => { phase = .running(left - 1, at: at) }
                .idle => { phase = .running(3, at: 2.0 * .up) }
            }
        }
    }
}
";

#[test]
fn another_enum_with_values_is_kept_too() {
    assert_eq!(errors(PHASES), Vec::<&str>::new());
    let running = |left: i64, y: f64| {
        Bytes::default()
            .byte(1)
            .uint(1)
            .int(left)
            .float(0.0)
            .float(y)
            .float(0.0)
            .done()
    };
    let idle = Bytes::default().byte(1).uint(0).done();
    assert_eq!(used(PHASES, "Clock", "clock", idle), running(3, 2.0));
    assert_eq!(
        used(PHASES, "Clock", "clock", running(3, 2.0)),
        running(2, 2.0)
    );
}

#[test]
fn a_kept_area_starts_as_none_and_the_engine_knows_its_shape() {
    let src = "component Plot {
    sync var corner: BlockPos? = none
    sync var zone: Area? = none
}
";
    assert_eq!(errors(src), Vec::<&str>::new());
    let backend = backend().expect("an engine");
    let decls = declared(&backend, &linked(build(&backend, &[("mod.pta", src)])));
    assert_eq!(default_of(&decls, "plot--public"), [0, 0]);
    let schema = format!("{:?}", schema_of(&decls, "plot--public"));
    // A place is three whole numbers; an area its cases, a box two places.
    assert!(schema.contains("I64"), "{schema}");
    assert!(schema.contains("box"), "{schema}");
    assert!(!schema.contains("F64"), "{schema}");
}

#[test]
fn a_var_keeps_an_area_or_a_place_only_as_one_that_may_be_missing() {
    // As a `Vec3`: nothing to start one at but `none`.
    for ty in ["BlockPos", "Area"] {
        let src = format!("component Plot {{\n    var at: {ty}\n}}\n");
        assert!(errors(&src).contains(&"P0407"), "{ty}: {:?}", errors(&src));
    }
}

// ---- 2. `==` on two areas, and on two places -------------------------------------

const SAME: &str = "component Plot {
    var out = 0
    var a: Area? = none
    var b: Area? = none
    var p: BlockPos? = none
    var q: BlockPos? = none

    on use(other) {
        if let x = a {
            if let y = b {
                if x == y { out += 1 }
                if x != y { out += 10 }
            }
        }
        if let x = p {
            if let y = q {
                if x == y { out += 100 }
                if x.above != y { out += 1000 }
                if x.above == y { out += 10000 }
            }
        }
    }
}
";

/// `SAME`'s part: `out`, then the two areas and the two places.
fn same(
    out: i64,
    a: ([i64; 3], [i64; 3]),
    b: ([i64; 3], [i64; 3]),
    p: [i64; 3],
    q: [i64; 3],
) -> Vec<u8> {
    let bytes = some_box(Bytes::default().int(out), a.0, a.1);
    let bytes = some_box(bytes, b.0, b.1);
    some_pos(some_pos(bytes, p), q).done()
}

#[test]
fn two_areas_are_equal_when_they_hold_the_same_cells() {
    assert_eq!(errors(SAME), Vec::<&str>::new());
    let run = |a, b, p, q| {
        let after = used(SAME, "Plot", "plot", same(0, a, b, p, q));
        let mut at = 0;
        let mut n = 0u64;
        let mut shift = 0;
        // `out` is the part's first value, a varint.
        loop {
            let byte = after[at];
            at += 1;
            n |= u64::from(byte & 0x7f) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                break;
            }
        }
        ((n >> 1) as i64) ^ -((n & 1) as i64)
    };
    let (lo, hi) = ([1, 2, 3], [4, 5, 6]);
    // The same box, either corner first, or its corners mixed: the same cells.
    assert_eq!(run((lo, hi), (lo, hi), lo, lo), 1101);
    assert_eq!(run((lo, hi), (hi, lo), lo, hi), 1001);
    assert_eq!(run((lo, hi), ([1, 5, 3], [4, 2, 6]), lo, [1, 3, 3]), 10001);
    // One cell more is another area.
    assert_eq!(run((lo, hi), (lo, [4, 5, 7]), hi, lo), 1010);
}

/// A list's `contains` asks `==` of each item.
const AMONG: &str = "component Plot {
    var out = 0
    var p: BlockPos? = none
    var a: Area? = none

    on use(other) {
        if let x = p {
            if [x.north, x.above].contains(x.above) { out += 1 }
            if [x.north, x.below].contains(x.above) { out += 10 }
            if let z = a {
                if [z, .box(x, to: x)].contains(.box(x, to: x)) { out += 100 }
                if [z].contains(.box(x, to: x.above)) { out += 1000 }
            }
        }
    }
}
";

#[test]
fn a_list_of_places_or_areas_says_whether_it_holds_one() {
    assert_eq!(errors(AMONG), Vec::<&str>::new());
    let start = some_box(
        some_pos(Bytes::default().int(0), [1, 2, 3]),
        [9, 9, 9],
        [9, 9, 9],
    );
    let after = some_box(
        some_pos(Bytes::default().int(101), [1, 2, 3]),
        [9, 9, 9],
        [9, 9, 9],
    );
    assert_eq!(used(AMONG, "Plot", "plot", start.done()), after.done());
}

#[test]
fn an_area_compares_only_with_an_area() {
    let src = "component Plot {
    var out = 0

    fn odd(a: Area, p: BlockPos) -> bool {
        return a == p
    }
}
";
    assert!(errors(src).contains(&"P0312"), "{:?}", errors(src));
}
