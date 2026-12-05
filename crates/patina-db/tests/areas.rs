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
    let src = "component Plot {\n    var at: BlockPos\n}\n";
    assert!(errors(src).contains(&"P0407"), "{:?}", errors(src));
    // An enum whose cases carry values is kept [A9], starting at a case that carries
    // nothing: every case of an `Area` carries values, so nothing starts one.
    let src = "component Plot {\n    var at: Area\n}\n";
    assert_eq!(errors(src), ["P0434"]);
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

// ---- 3. `contains`, `cells` and `bounds` on an area ------------------------------

const ASKED: &str = "component Plot {
    var out = 0
    var a: Area? = none
    var p: BlockPos? = none
    var b: Area? = none

    on use(other) {
        if let z = a {
            if let x = p {
                if z.contains(x) { out += 1 }
                if z.contains(x.above) { out += 10 }
                if z.contains(x.below) { out += 100 }
                out += 1000 * z.cells.count
                let cells = z.cells
                if let c = cells[0] { if c == x { out += 10000 } }
                if let c = cells[1] { if c == x.east { out += 100000 } }
                if let c = cells[2] { if c == x.south { out += 1000000 } }
                if let c = cells[4] { if c == x.above { out += 10000000 } }
                for c in z.cells {
                    if !z.contains(c) { out = -1 }
                }
            }
            b = z.bounds
        }
    }
}
";

/// `ASKED`'s part: `out`, the area, the place, and the bounds (none).
fn asked(out: i64, a: ([i64; 3], [i64; 3]), p: [i64; 3]) -> Bytes {
    some_pos(some_box(Bytes::default().int(out), a.0, a.1), p)
}

#[test]
fn an_area_says_what_it_holds_its_cells_and_its_bounds() {
    assert_eq!(errors(ASKED), Vec::<&str>::new());
    // Corners mixed: the box from (1, 4, 3) to (2, 5, 4), eight cells.
    let a = ([2, 5, 3], [1, 4, 4]);
    let start = asked(0, a, [1, 4, 3]).byte(0);
    // The cells from the smaller corner, `x` first, then `z`, then `y`; the bounds
    // the same box, its smaller corner first.
    let after = some_box(asked(11118011, a, [1, 4, 3]), [1, 4, 3], [2, 5, 4]);
    assert_eq!(used(ASKED, "Plot", "plot", start.done()), after.done());
}

#[test]
fn an_area_of_more_cells_than_a_fill_takes_fails_the_run_that_lists_them() {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", ASKED)]));
    let mut h = Scripted::new();
    let start = asked(0, ([0, 0, 0], [100, 100, 100]), [1, 4, 3]).byte(0);
    h.parts.insert((4, part("plot")), start.done());
    let mut run = Run::new(&linked, h);
    assert!(run.dispatch("Plot", "use", (4, 40), (5, 50)).is_err());
    let said = run.host().failing.join(" / ");
    assert!(said.contains("at most 32768 cells"), "{said}");
    // A box one cell thick of 32,768 cells is listed.
    let mut h = Scripted::new();
    let start = asked(0, ([0, 0, 0], [127, 255, 0]), [500, 4, 3]).byte(0);
    h.parts.insert((4, part("plot")), start.done());
    let mut run = Run::new(&linked, h);
    run.dispatch("Plot", "use", (4, 40), (5, 50)).unwrap();
}

// ---- 4. a `BlockPos` made from numbers, in an entity's code ------------------------

/// Circuit's board: server code names its cells by their numbers.
const BOARD: &str = "component Board {
    var out = 0
    var corner: BlockPos? = none
    var zone: Area? = none

    on use(other) {
        let x = 4
        let cell = BlockPos(x, y: 64, z: -2)
        corner = cell
        zone = Area.box(cell, to: BlockPos(x: 12, z: 6, y: 64))
        if let z = zone { out = z.cells.count }
    }
}
";

#[test]
fn an_entitys_code_makes_a_place_from_its_numbers() {
    assert_eq!(errors(BOARD), Vec::<&str>::new());
    let start = Bytes::default().int(0).byte(0).byte(0).done();
    let after = some_box(
        some_pos(Bytes::default().int(81), [4, 64, -2]),
        [4, 64, -2],
        [12, 64, 6],
    );
    assert_eq!(used(BOARD, "Board", "board", start), after.done());
}

#[test]
fn a_place_from_numbers_names_each_of_its_three() {
    let with = |made: &str| {
        format!(
            "component Board {{\n    var out = 0\n\n    on use(other) {{\n        let cell = {made}\n        out = cell.x\n    }}\n}}\n"
        )
    };
    // Each number says which it is, as a struct's fields do.
    assert!(errors(&with("BlockPos(1, 2, 3)")).contains(&"P0430"));
    assert!(errors(&with("BlockPos(x: 1, y: 2)")).contains(&"P0433"));
    assert!(errors(&with("BlockPos(x: 1, y: 2, w: 3)")).contains(&"P0431"));
    assert!(!errors(&with("BlockPos(x: 1.5, y: 2, z: 3)")).is_empty());
}

/// The e2e's plot (`e2e/manifold/tests/areas.rs`), which runs in a real server
/// through a save and a load, builds.
#[test]
fn the_e2e_plot_builds() {
    let plot = include_str!("../../../tests/mods/patina-areas/scripts/plot.pta");
    assert_eq!(errors(plot), Vec::<&str>::new());
}
