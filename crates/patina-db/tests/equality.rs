//! `==` and `!=` on two lists (T3, dec:1140) and on two structs (dec:1001): a list is
//! equal to another of its type when it has as many items and each is `==` to the
//! other's at its place; a struct when every field is. Each mod is built from
//! strings against Manifold's real host bundle and its linked module run on a
//! scripted host (`patina_interp::scripted`). Fails without an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// The codes of a build's errors (each said, should a test fail).
fn errors(src: &str) -> Vec<&'static str> {
    errors_said(src).into_iter().map(|(c, _)| c).collect()
}

/// A build's errors: each one's code and what it says.
fn errors_said(src: &str) -> Vec<(&'static str, String)> {
    let backend = backend().expect("an engine");
    build(&backend, &[("mod.pta", src)])
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            eprintln!("{}: {} {:?}", d.code, d.message, d.help);
            (d.code, format!("{} {:?}", d.message, d.help))
        })
        .collect()
}

/// One `use` of `component` (whose part is one int, `out`, from 0) on entity 4,
/// from entity 5: `out` after.
fn out_after_use(src: &str, component: &str, local: &str) -> i64 {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", src)]));
    let mut h = Scripted::new();
    h.parts
        .insert((4, part(local)), Bytes::default().int(0).done());
    let mut run = Run::new(&linked, h);
    run.dispatch(component, "use", (4, 40), (5, 50)).unwrap();
    let after = run.host().parts[&(4, part(local))].clone();
    // `out` is the part's one value, a zigzag varint.
    let (mut n, mut shift) = (0u64, 0);
    for byte in after {
        n |= u64::from(byte & 0x7f) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            break;
        }
    }
    ((n >> 1) as i64) ^ -((n & 1) as i64)
}

// ---- 1. two lists --------------------------------------------------------------

const LISTS: &str = "enum Light {
    red
    green
}

component Lists {
    var out = 0

    on use(other) {
        let a = [1, 2, 3]
        var b: [int] = []
        b.add(1)
        b.add(2)
        b.add(3)
        if a == b { out += 1 }
        if a != b { out += 2 }
        b.add(4)
        if a == b { out += 4 }
        if a == [1, 2, 4] { out += 8 }
        if a != [1, 2, 4] { out += 16 }
        var e1: [int] = []
        var e2: [int] = []
        if e1 == e2 { out += 32 }
        if [\"a\", \"bc\"] == [\"a\", \"bc\"] { out += 64 }
        if [\"a\", \"bc\"] == [\"ab\", \"c\"] { out += 128 }
        if [Light.red, Light.green] == [Light.red, Light.green] { out += 256 }
        if [[1], [2, 3]] == [[1], [2, 3]] { out += 512 }
        if [[1], [2, 3]] == [[1, 2], [3]] { out += 1024 }
        if [1.5, 2.0] == [1.5, 2.0] { out += 2048 }
        if [true] != [false] { out += 4096 }
        if [other] == [other] { out += 8192 }
        if [other] == [] { out += 16384 }
        if [2s, 3s] != [2s, 3s] { out += 32768 }
    }
}
";

#[test]
fn two_lists_are_equal_when_their_items_are_at_each_place() {
    assert_eq!(errors(LISTS), Vec::<&str>::new());
    assert_eq!(
        out_after_use(LISTS, "Lists", "lists"),
        1 + 16 + 32 + 64 + 256 + 512 + 2048 + 4096 + 8192
    );
}

/// Places and areas in lists compare as `==` has them: a box written either corner
/// first is the same box [B6; areas].
const CELLS: &str = "component Cells {
    var out = 0

    on use(other) {
        let p = BlockPos(x: 1, y: 2, z: 3)
        let q = BlockPos(x: 4, y: 5, z: 6)
        if [p, q] == [p, q] { out += 1 }
        if [p, q] == [q, p] { out += 2 }
        if [Area.box(p, to: q)] == [Area.box(q, to: p)] { out += 4 }
        if [Area.box(p, to: q)] == [Area.box(p, to: p)] { out += 8 }
        if [[p], [q, p.above]] == [[p], [q, p.above]] { out += 16 }
    }
}
";

#[test]
fn lists_of_places_and_areas_compare_by_their_cells() {
    assert_eq!(errors(CELLS), Vec::<&str>::new());
    assert_eq!(out_after_use(CELLS, "Cells", "cells"), 1 + 4 + 16);
}

/// A list kept in a var compares with one made in the run.
const KEPT: &str = "component Kept {
    var out = 0
    var seen: [string] = []

    on use(other) {
        seen.add(\"x\")
        seen.add(\"y\")
        if seen == [\"x\", \"y\"] { out += 1 }
        let copy = seen
        seen.add(\"z\")
        if seen != copy { out += 2 }
        if copy == [\"x\", \"y\"] { out += 4 }
    }
}
";

#[test]
fn a_kept_list_compares_with_one_made_in_the_run() {
    assert_eq!(errors(KEPT), Vec::<&str>::new());
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", KEPT)]));
    let mut h = Scripted::new();
    let start = Bytes::default().int(0).uint(0).done();
    h.parts.insert((4, part("kept")), start);
    let mut run = Run::new(&linked, h);
    run.dispatch("Kept", "use", (4, 40), (5, 50)).unwrap();
    let after = run.host().parts[&(4, part("kept"))].clone();
    // `out` first: 7, zigzagged.
    assert_eq!(after[0], 14, "{after:?}");
}

// ---- 2. two structs ------------------------------------------------------------

const STRUCTS: &str = "struct Offer {
    price: int
    name: string
}

struct Stall {
    owner: Entity?
    offer: Offer
    at: BlockPos
}

component Market {
    var out = 0

    on use(other) {
        let a = Offer(price: 3, name: \"apple\")
        let b = Offer(price: 3, name: \"apple\")
        if a == b { out += 1 }
        if a != b { out += 2 }
        if a == Offer(price: 4, name: \"apple\") { out += 4 }
        if a == Offer(price: 3, name: \"apples\") { out += 8 }
        if a == Offer(price: 3, name: \"Apple\") { out += 16 }
        let p = BlockPos(x: 1, y: 2, z: 3)
        let s = Stall(owner: none, offer: a, at: p)
        if s == Stall(owner: none, offer: b, at: p) { out += 32 }
        if s == Stall(owner: other, offer: b, at: p) { out += 64 }
        let t = Stall(owner: other, offer: b, at: p)
        if t == Stall(owner: other, offer: a, at: p) { out += 128 }
        if t == Stall(owner: other, offer: a, at: p.above) { out += 256 }
        if [a, b] == [b, a] { out += 512 }
        if [a].contains(Offer(price: 3, name: \"apple\")) { out += 1024 }
        if [a].contains(Offer(price: 3, name: \"pear\")) { out += 2048 }
        if [s, t] != [s, s] { out += 4096 }
    }
}
";

#[test]
fn two_structs_are_equal_when_every_field_is() {
    assert_eq!(errors(STRUCTS), Vec::<&str>::new());
    assert_eq!(
        out_after_use(STRUCTS, "Market", "market"),
        1 + 32 + 128 + 512 + 1024 + 4096
    );
}

/// A list of lists, and a list of them, asks `contains` by the same `==`.
const AMONG: &str = "component Among {
    var out = 0

    on use(other) {
        let rows = [[1, 2], [3]]
        if rows.contains([3]) { out += 1 }
        if rows.contains([1]) { out += 2 }
        if rows.contains([1, 2]) { out += 4 }
    }
}
";

#[test]
fn a_list_of_lists_says_whether_it_holds_one() {
    assert_eq!(errors(AMONG), Vec::<&str>::new());
    assert_eq!(out_after_use(AMONG, "Among", "among"), 1 + 4);
}

/// A struct holding a list comes only from data in this compiler (P0433), so its
/// `==` is built and linked here; the list's own `==` is run above.
#[test]
fn a_struct_holding_a_list_compares_too() {
    let src = "struct Bag {
    name: string
    tags: [string]
}

struct Shelf {
    bags: [Bag]
    owner: Entity?
}

component Map {
    var out = 0

    fn same(a: Shelf, b: Shelf) -> bool {
        return a == b || a.bags != b.bags
    }

    fn among(a: [Shelf], b: Shelf) -> bool {
        return a.contains(b)
    }
}
";
    assert_eq!(errors(src), Vec::<&str>::new());
    let backend = backend().expect("an engine");
    linked(build(&backend, &[("mod.pta", src)]));
}

// ---- 3. what still isn't compared ----------------------------------------------

#[test]
fn a_struct_with_a_field_eq_does_not_compare_is_refused_and_named() {
    let src = "struct Spot {
    name: string
    at: Vec3
}

component Map {
    var out = 0

    fn same(a: Spot, b: Spot) -> bool {
        return a == b
    }
}
";
    let e = errors_said(src);
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(e[0].0, "P0903", "{e:?}");
    assert!(e[0].1.contains("`at`"), "the field is named: {e:?}");
}

#[test]
fn a_list_of_what_eq_does_not_compare_is_refused() {
    for (ty, item) in [
        ("[Vec3]", "Vec3"),
        ("[int?]", "int?"),
        ("[[int: int]]", "[int: int]"),
    ] {
        let src = format!(
            "component Map {{
    var out = 0

    fn same(a: {ty}, b: {ty}) -> bool {{
        return a == b
    }}
}}
"
        );
        let e = errors_said(&src);
        assert_eq!(e.len(), 1, "{ty}: {e:?}");
        assert_eq!(e[0].0, "P0903", "{ty}: {e:?}");
        assert!(e[0].1.contains(item), "{ty}: the item is named: {e:?}");
    }
}

#[test]
fn a_struct_holding_a_map_is_still_refused() {
    let src = "struct Ledger {
    owed: [int: int]
}

component Map {
    var out = 0

    fn same(a: Ledger, b: Ledger) -> bool {
        return a != b
    }

    fn among(a: [Ledger], b: Ledger) -> bool {
        return a.contains(b)
    }
}
";
    assert_eq!(errors(src), ["P0903", "P0903"]);
}

#[test]
fn a_list_and_a_struct_compare_only_with_their_own_type() {
    let src = "struct One {
    n: int
}

struct Other {
    n: int
}

component Map {
    var out = 0

    fn a(x: One, y: Other) -> bool {
        return x == y
    }

    fn b(x: [int], y: [string]) -> bool {
        return x == y
    }
}
";
    assert_eq!(errors(src), ["P0312", "P0312"]);
}
