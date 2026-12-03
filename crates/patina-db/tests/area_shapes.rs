//! TIER-2 A6's shapes: `Area.sphere(centre, radius:)` and `Area.column(base, radius:,
//! height:)` beside `Area.box`, with `contains`, `cells`, `bounds` and `==` worked out
//! in the compiled code. Each mod is built from strings against Manifold's real host
//! bundle and its linked module run on a scripted host. Fails without an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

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

/// One `use` of `component` on entity 4, its part `local` starting at `start`: the
/// part after.
fn used(src: &str, component: &str, local: &str, start: Vec<u8>) -> Vec<u8> {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", src)]));
    let mut h = Scripted::new();
    h.parts.insert((4, part(local)), start);
    let mut run = Run::new(&linked, h);
    run.dispatch(component, "use", (4, 40), (5, 50)).unwrap();
    run.host().parts[&(4, part(local))].clone()
}

const SHAPES: &str = "component Shapes {
    var counts = 0
    var held = 0
    var same = 0
    var whole = 0

    on use(other) {
        let c = BlockPos(x: 10, y: -5, z: 3)
        // How many cells each holds, two digits each.
        counts += Area.sphere(c, radius: 0).cells.count
        counts += 100 * Area.sphere(c, radius: 1).cells.count
        counts += 10000 * Area.sphere(c, radius: 2).cells.count
        counts += 1000000 * Area.column(c, radius: 1, height: 3).cells.count
        counts += 100000000 * Area.column(c, radius: 0, height: 0).cells.count
        counts += 10000000000 * Area.sphere(c, radius: -3).cells.count

        // What each holds, one digit a question.
        let s = Area.sphere(c, radius: 2)
        let k = Area.column(c, radius: 1, height: 3)
        if s.contains(BlockPos(x: 11, y: -4, z: 4)) { held += 1 }
        if s.contains(BlockPos(x: 12, y: -4, z: 3)) { held += 10 }
        if s.contains(BlockPos(x: 10, y: -3, z: 3)) { held += 100 }
        if k.contains(BlockPos(x: 10, y: -3, z: 3)) { held += 1000 }
        if k.contains(BlockPos(x: 10, y: -2, z: 3)) { held += 10000 }
        if k.contains(BlockPos(x: 10, y: -6, z: 3)) { held += 100000 }
        if k.contains(BlockPos(x: 11, y: -5, z: 4)) { held += 1000000 } // off the axis by more than 1
        if k.contains(BlockPos(x: 9, y: -4, z: 3)) { held += 10000000 }

        // `==`: the same shape and the same cells.
        if s == Area.sphere(c, radius: 2) { same += 1 }
        if Area.sphere(c, radius: -1) == Area.sphere(c, radius: 0) { same += 10 }
        if s != Area.column(c, radius: 2, height: 1) { same += 100 }
        if Area.column(c, radius: 1, height: 0) == Area.column(c, radius: 1, height: 1) { same += 1000 }
        if Area.sphere(c, radius: 0) != Area.box(c, to: c) { same += 10000 }
        if s != Area.sphere(c.above, radius: 2) { same += 100000 }
        if k == Area.column(c, radius: 1, height: 3) { same += 1000000 }
        if k != Area.column(c, radius: 1, height: 4) { same += 10000000 }

        // The bounds, and every cell listed is one the shape holds.
        if s.bounds == Area.box(BlockPos(x: 8, y: -7, z: 1), to: BlockPos(x: 12, y: -3, z: 5)) { whole += 1 }
        if k.bounds == Area.box(BlockPos(x: 9, y: -5, z: 2), to: BlockPos(x: 11, y: -3, z: 4)) { whole += 10 }
        for cell in s.cells {
            if !s.contains(cell) { whole = -1 }
        }
        for cell in k.cells {
            if !k.contains(cell) { whole = -1 }
        }
        // A sphere's cells start at its lowest layer's first held cell.
        let cells = s.cells
        if let first = cells[0] { if first == BlockPos(x: 10, y: -7, z: 3) { whole += 100 } }
    }
}
";

#[test]
fn a_sphere_and_a_column_hold_their_cells() {
    assert_eq!(errors(SHAPES), Vec::<&str>::new());
    let start = Bytes::default().int(0).int(0).int(0).int(0).done();
    let after = Bytes::default()
        // 1 cell; 7; 33; 15; 1; 1.
        .int(1_01_15_33_07_01)
        .int(10001101)
        .int(11111111)
        .int(111)
        .done();
    assert_eq!(used(SHAPES, "Shapes", "shapes", start), after);
}

#[test]
fn a_shapes_sizes_are_whole_numbers() {
    for (area, code) in [
        ("Area.sphere(c, radius: 1.5)", "P0301"),
        ("Area.column(c, radius: 1, height: 2s)", "P0301"),
    ] {
        let src = format!(
            "component Shapes {{\n    on use(other) {{\n        let c = BlockPos(x: 1, y: 2, z: 3)\n        let a = {area}\n    }}\n}}\n"
        );
        let got = errors(&src);
        assert!(
            got.iter().any(|e| e.starts_with(code)),
            "`{area}`: {got:?}"
        );
    }
}

/// A shape's cells are its bounds' cells it holds, and its bounds count toward
/// the cap: a sphere of radius 16 is past it.
#[test]
fn a_shape_past_the_cap_fails_the_run() {
    let src = "component Shapes {
    var n = 0
    on use(other) {
        n = Area.sphere(BlockPos(x: 0, y: 0, z: 0), radius: 16).cells.count
    }
}
";
    assert_eq!(errors(src), Vec::<&str>::new());
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", src)]));
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("shapes")), Bytes::default().int(0).done());
    let mut run = Run::new(&linked, h);
    assert!(run.dispatch("Shapes", "use", (4, 40), (5, 50)).is_err());
    let said = run.host().failing.join(" / ");
    assert!(said.contains("at most 32768 cells"), "{said}");
}
