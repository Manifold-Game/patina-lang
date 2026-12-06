//! Rung 16's bytes (`specs/rung-16.md`, section 4, stage 6): what a mod's brushes add
//! to its shipped component (without its names). The first brush brings the
//! `enki:brush` extender (`describe`, `invoke`, the brush API's codec); each further
//! brush its own code and its row of the tables. Printed as a table for the report,
//! and held to the gates ([`GATES`]). A mod without a brush is byte for byte what it
//! was (`brushes_build`). The compiler's output is the same whichever profile the
//! compiler is built at.

mod review_sema_support;

use review_sema_support::*;

/// The mod a brush is added to: one component, and no system.
const BARE: &str = "component Base {
    var n = 0
}
";

/// The least a `cell` brush is: every cell stone.
fn fill(name: &str) -> String {
    format!(
        "\nbrush {name} {{\n    fn cell(at: BlockPos, now: Block) -> Block? {{\n        return @base:stone\n    }}\n}}\n"
    )
}

/// The least an `on stroke` brush is: stone on every cell of the stroke's area.
fn mark(name: &str) -> String {
    format!(
        "\nbrush {name} {{\n    on stroke(area: BrushArea) {{\n        for at in area.cells {{\n            edit.set(at, block: @base:stone)\n        }}\n    }}\n}}\n"
    )
}

/// A built mod's bytes: shipped (without the two names sections).
fn shipped_files(files: &[(&str, &str)]) -> i64 {
    use wasmparser::{Parser, Payload};
    let o = build(files).expect("an engine");
    o.clean();
    let linked = o.build.linked.as_ref().expect("it links");
    let mut names = 0;
    for p in Parser::new(0).parse_all(&linked.core) {
        if let Payload::CustomSection(c) = p.unwrap()
            && c.name() == "name"
        {
            names += c.range().len();
        }
    }
    let mut depth = 0u32;
    for p in Parser::new(0).parse_all(&linked.component) {
        match p.unwrap() {
            Payload::Version { .. } => depth += 1,
            Payload::End(_) => depth -= 1,
            Payload::CustomSection(c) if depth == 1 && c.name() == "component-name" => {
                names += c.range().len()
            }
            _ => {}
        }
    }
    (linked.component.len() - names) as i64
}

fn shipped(text: &str) -> i64 {
    shipped_files(&[("scripts/p.pta", text)])
}

/// The gates (measured + 10%, rounded down): each thing's first use and a further
/// one, in bytes of a shipped mod, at most. Beside each, what it measured when the
/// gates were asserted (engine bulk-5 `49143d361c`, batch D). Every brush shares the
/// request's codec, its targets' loop and its replies: a further brush is its own
/// options, constants and code (5,118 bytes a further `cell` brush when each carried
/// its own codec).
///
/// Batch D re-set them (main `3a5bac6` on the same engine: 7,546 / 472, 6,929 / 480,
/// 1,785, 13,711, 13,196 / 1,460). Rung 18's D1 collects editor code after the game's
/// components, so a brush-only mod keeps no game frame: 58 bytes a brush mod, and
/// strata's dead frame codec for its list option, 1,222. lang-core-2's `xs[i]` in a
/// brush's code (one form for all code) is 16 bytes more in strata; `random(from:)`'s
/// draw, loaded straight after its fault, 17 fewer in scatter_trees.
const GATES: &[(&str, i64, i64)] = &[
    // 7,488 / 414
    (
        "a `cell` brush (the extender, the codec; a further one)",
        8_236,
        455,
    ),
    // 6,871 / 422
    (
        "an `on stroke` brush (the extender, the codec, the area; a further one)",
        7_558,
        464,
    ),
    // 1,727: the area's members and the stroke's reply
    ("an `on stroke` brush beside a `cell` brush", 1_899, 0),
    // 12,505 (the SDK's brush-strata: 403,670)
    ("strata's mod", 13_755, 0),
    // 13,121 / 1,382
    ("scatter_trees' mod (a further ScatterTrees)", 14_433, 1_520),
];

#[test]
fn what_a_mods_brushes_cost_in_bytes() {
    let bare = shipped(BARE);
    let cell1 = shipped(&format!("{BARE}{}", fill("Fill")));
    let cell2 = shipped(&format!("{BARE}{}{}", fill("Fill"), fill("Flood")));
    let stroke1 = shipped(&format!("{BARE}{}", mark("Mark")));
    let stroke2 = shipped(&format!("{BARE}{}{}", mark("Mark"), mark("Smear")));
    // A stroke brush beside a cell brush: what the area's members add to a mod
    // that has the extender already.
    let both = shipped(&format!("{BARE}{}{}", fill("Fill"), mark("Mark")));
    let strata = shipped(&read("examples/scripts/10-scatter-brush/strata.pta"));
    let scatter = read("examples/scripts/10-scatter-brush/scatter_trees.pta");
    let trees = shipped(&scatter);
    let trees2 = shipped(&format!(
        "{scatter}\n{}",
        scatter.replace("brush ScatterTrees", "brush ScatterShrubs")
    ));

    let rows: Vec<(&str, i64, i64)> = vec![
        (
            "a `cell` brush (the extender, the codec; a further one)",
            cell1 - bare,
            cell2 - cell1,
        ),
        (
            "an `on stroke` brush (the extender, the codec, the area; a further one)",
            stroke1 - bare,
            stroke2 - stroke1,
        ),
        (
            "an `on stroke` brush beside a `cell` brush",
            both - cell1,
            0,
        ),
        ("strata's mod", strata, 0),
        (
            "scatter_trees' mod (a further ScatterTrees)",
            trees,
            trees2 - trees,
        ),
    ];
    println!("| What | First use | A further use |");
    println!("|---|---|---|");
    for (what, first, further) in &rows {
        println!("| {what} | {first} | {further} |");
    }
    println!("a mod of one component, no brush: {bare}");
    for (what, first, further) in GATES {
        let (_, f, g) = rows.iter().find(|(w, ..)| w == what).expect("a row");
        assert!(f <= first, "{what}: first use {f} over its gate {first}");
        assert!(
            g <= further,
            "{what}: a further use {g} over its gate {further}"
        );
    }
}

/// Rung 16, cost: a brush mod's heap is one page past its data, until the engine's
/// reset of a metered instance is cheaper than making a new one (each stroke's lane
/// makes one): the core module's memory starts at its data's pages and one more.
#[test]
fn a_brush_mods_heap_is_one_page() {
    use wasmparser::{DataKind, Operator, Parser, Payload};
    let src = format!("{BARE}{}{}", fill("Stone"), mark("Mark"));
    let Some(o) = build(&[("brushes.pta", &src)]) else {
        return;
    };
    o.clean();
    let linked = o.build.linked.as_ref().expect("it links");
    let (mut initial, mut end) = (None, 0u64);
    for p in Parser::new(0).parse_all(&linked.core) {
        match p.unwrap() {
            Payload::MemorySection(r) => {
                for m in r {
                    initial = Some(m.unwrap().initial);
                }
            }
            Payload::DataSection(r) => {
                for d in r {
                    let d = d.unwrap();
                    if let DataKind::Active { offset_expr, .. } = d.kind {
                        let mut ops = offset_expr.get_operators_reader();
                        if let Operator::I32Const { value } = ops.read().unwrap() {
                            end = end.max(value as u64 + d.data.len() as u64);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let data_pages = end.next_multiple_of(16).div_ceil(65536).max(1);
    assert_eq!(initial, Some(data_pages + 1), "data ends at {end}");
}
