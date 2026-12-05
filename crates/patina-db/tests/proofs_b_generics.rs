//! Proofs of decided rules of traits and a mod's generic functions (decision-proofs,
//! unit r4/proofs-b): a trait offered by both structs and components is a value; a
//! function that waits, or is started, keeps the generic function itself; a function
//! with two trait parameters has a copy only for a call giving a struct for each.
//! Each mod is built from strings against Manifold's real host bundle; fails without
//! an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

fn total_after(linked: &patina_manifold::Linked) -> Vec<u8> {
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((4, part("board")), Bytes::default().int(0).done());
    let mut run = Run::new(linked, h);
    run.dispatch("Board", "use", (4, 40), (5, 50)).unwrap();
    run.host().parts[&(4, part("board"))].clone()
}

fn names(linked: &patina_manifold::Linked) -> Vec<String> {
    linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.clone())
        .filter(|n| n.starts_with("Board."))
        .collect()
}

fn has(linked: &patina_manifold::Linked, name: &str) -> bool {
    linked.pir.function(name).is_some()
}

const SHAPES: &str = "trait Shape {
    fn area() -> int
}

struct Square: Shape {
    side: int

    fn area() -> int {
        return side * side
    }
}

struct Rect: Shape {
    w: int
    h: int

    fn area() -> int {
        return w * h
    }
}
";

/// A trait both a struct and a component offer is a value: a struct is given for it
/// as a parameter, and a struct's field is of it.
#[test]
fn a_trait_offered_by_both_structs_and_components_is_a_value() {
    let Some(backend) = backend() else { return };
    let src = format!(
        "{SHAPES}
struct Framed {{
    inner: Shape
}}

component Tile: Shape {{
    var side = 2

    fn area() -> int {{
        return side * side
    }}
}}

component Board {{
    var total = 0

    fn add(s: Shape) {{
        total += s.area()
    }}

    on use(by) {{
        add(Square(side: 3))
        add(Rect(w: 2, h: 5))
    }}
}}
"
    );
    let b = build(&backend, &[("board.pta", &src)]);
    let errs: Vec<_> = b
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect();
    assert_eq!(errs, [], "a struct is given where the trait is wanted");
    assert_eq!(total_after(&linked(b)), Bytes::default().int(19).done());
}

/// A function that waits, and one that is started, keep the generic function
/// itself: a paused call is resumed by the function's own name.
#[test]
fn a_function_that_waits_or_is_started_keeps_the_generic_function() {
    let Some(backend) = backend() else { return };
    let src = format!(
        "{SHAPES}
component Board {{
    var total = 0
    var later: Task? = none

    fn slow(s: Shape) {{
        wait 1s
        total += s.area()
    }}

    fn add(s: Shape) {{
        total += s.area()
    }}

    on use(by) {{
        add(Square(side: 3))
        later = start slow(Rect(w: 2, h: 5))
    }}
}}
"
    );
    let linked = linked(build(&backend, &[("board.pta", &src)]));
    let all = names(&linked);
    assert!(has(&linked, "Board.slow"), "the started one stays: {all:?}");
    assert!(
        !has(&linked, "Board.add"),
        "the plain one is left out: {all:?}"
    );
    assert!(has(&linked, "Board.add#Square"), "{all:?}");
}

/// A function with two trait parameters has a copy only for a call that gives a
/// struct for each; a call passing a trait value on uses the function itself.
#[test]
fn two_trait_parameters_are_copied_only_for_a_struct_each() {
    let Some(backend) = backend() else { return };
    let body = |relay: bool| {
        format!(
            "{SHAPES}
component Board {{
    var total = 0

    fn pair(a: Shape, b: Shape) {{
        total += a.area() * 100 + b.area()
    }}
{}
    on use(by) {{
        pair(Square(side: 3), b: Rect(w: 2, h: 5))
{}    }}
}}
",
            if relay {
                "\n    pub fn relay(s: Shape) {\n        pair(s, b: Square(side: 1))\n    }\n"
            } else {
                ""
            },
            if relay {
                "        relay(Rect(w: 1, h: 4))\n"
            } else {
                ""
            },
        )
    };
    let linked1 = linked(build(&backend, &[("board.pta", &body(false))]));
    assert_eq!(total_after(&linked1), Bytes::default().int(910).done());
    let all = names(&linked1);
    let copies: Vec<_> = all
        .iter()
        .filter(|n| n.starts_with("Board.pair#"))
        .collect();
    assert_eq!(
        copies.len(),
        1,
        "one copy, for the call giving a struct each: {all:?}"
    );
    assert!(
        !has(&linked1, "Board.pair"),
        "the function itself is left out: {all:?}"
    );
    let linked2 = linked(build(&backend, &[("board.pta", &body(true))]));
    assert_eq!(
        total_after(&linked2),
        Bytes::default().int(910 + 401).done()
    );
    let all = names(&linked2);
    assert!(
        has(&linked2, "Board.pair"),
        "a call passing a trait value on uses the function itself: {all:?}"
    );
}
