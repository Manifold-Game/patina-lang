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
/// gates were asserted (engine `6d2df9a353`, rung 16 stage 6). Every brush shares the
/// request's codec, its targets' loop and its replies: a further brush is its own
/// options, constants and code (5,118 bytes a further `cell` brush when each carried
/// its own codec).
const GATES: &[(&str, i64, i64)] = &[
    // 7,562 / 488
    (
        "a `cell` brush (the extender, the codec; a further one)",
        8_318,
        536,
    ),
    // 6,952 / 503
    (
        "an `on stroke` brush (the extender, the codec, the area; a further one)",
        7_647,
        553,
    ),
    // 1,808: the area's members and the stroke's reply
    ("an `on stroke` brush beside a `cell` brush", 1_988, 0),
    // 13,553 (the SDK's brush-strata: 403,670)
    ("strata's mod", 14_908, 0),
    // 13,126 / 1,564
    ("scatter_trees' mod (a further ScatterTrees)", 14_438, 1_720),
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
