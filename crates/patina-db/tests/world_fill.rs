//! `wait world.fill(area, with: @kind)` and the `Area` type (`specs/area-type.md`).
//! Against Manifold's real host bundle; without an engine it fails
//! (`review_driver_support/engine.rs`).
//!
//! - `Area.box(a, to: b)` is a value: made, handed to a function, matched by its
//!   shape; a `match` over one needs `else` (P0715), since more shapes may come.
//! - `world.fill` is only waited (P0824). The wait gives the count changed and
//!   fails `FillError`, which is handled where it stands: `??` or `match` (P0703).
//! - A mod that fills links onto `world-edit.fill` and pauses through
//!   `tasks.pause-on`; its run is the e2e's (`e2e/manifold/tests/world_fill.rs`).

mod review_backend_support;

use review_backend_support::*;

const MASON_DEF: &str = r#"Block(
    name: "game:mason",
    properties: [(name: "count", kind: Int(min: 0, max: 15), default: 0)],
    traits: { "manifold:usable": true },
)"#;

/// A block `Mason` whose members are `members`, after its definition's.
fn mason(members: &str) -> String {
    format!("block Mason {{\n{members}}}\n")
}

/// A build of `src`, with the mason's definition and `build.state`.
fn built(src: &str) -> patina_db::Build {
    let backend = backend().expect("an engine");
    let mut db = patina_db::Db::new(std::sync::Arc::clone(&backend));
    let mut a = assets();
    a.add_block(patina_manifold::block_defs::read("mason.block.ron", MASON_DEF).unwrap());
    db.set_assets(a);
    db.set_uses(vec!["build.state".into(), "build.edit".into()]);
    db.set_file("scripts/mason.pta", src.to_string());
    db.build(MOD, &Default::default())
}

/// The codes of a build's errors (each said, should a test fail).
fn errors(src: &str) -> Vec<&'static str> {
    built(src)
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            eprintln!("{}: {}", d.code, d.message);
            d.code
        })
        .collect()
}

/// A box above the mason: its two corners, the far one first.
const BOX: &str = "Area.box(block.position.above.above.north.east, to: block.position.above)";

#[test]
fn an_area_is_a_value() {
    // Made in a block's code, handed to a function, matched by its shape.
    let src = format!(
        "component Plot {{
    sync var widths = 0

    pub fn measure(of: Area) {{
        match of {{
            .box(from, to) => {{ widths += to.x - from.x + 1 }}
            else => {{ return }}
        }}
    }}
}}

{}",
        mason(&format!(
            "    needs plot: Plot\n\n    on use(player: Player) {{\n        plot.measure({BOX})\n    }}\n"
        ))
    );
    assert_eq!(errors(&src), Vec::<&str>::new());
    // More shapes may come: a match over one needs `else`.
    let src = "component Plot {
    sync var w = 0

    pub fn measure(of: Area) {
        match of {
            .box(from, to) => { w = to.x - from.x }
        }
    }
}
";
    assert!(errors(src).contains(&"P0715"), "{:?}", errors(src));
}

#[test]
fn a_fill_is_waited_and_its_failure_handled() {
    let ok = mason(&format!(
        "    fn pave() {{
        let n = wait world.fill({BOX}, with: @base:stone) ?? 0
        block.count = min(max(n, 0), 15)
    }}

    fn pave_or_stop() {{
        let n = wait world.fill({BOX}, with: @base:stone) ?? return
        block.count = min(max(n, 0), 15)
    }}

    fn pave_and_say() {{
        match wait world.fill({BOX}, with: @base:stone) {{
            n: int => {{ block.count = min(max(n, 0), 15) }}
            .refused(reason) => {{ print(reason) }}
            .conflict => {{ block.count = 0 }}
        }}
    }}

    on use(player: Player) {{
        start pave()
    }}
"
    ));
    assert_eq!(errors(&ok), Vec::<&str>::new());
    // Not waited: a fill takes ticks.
    let src = mason(&format!(
        "    fn pave() {{\n        let n = world.fill({BOX}, with: @base:stone) ?? 0\n    }}\n"
    ));
    assert!(errors(&src).contains(&"P0824"), "{:?}", errors(&src));
    // Its failure, not handled.
    let src = mason(&format!(
        "    fn pave() {{\n        let n = wait world.fill({BOX}, with: @base:stone)\n    }}\n"
    ));
    assert!(errors(&src).contains(&"P0703"), "{:?}", errors(&src));
    // A function that waits can't fail, so `try` doesn't pass it up.
    let src = mason(&format!(
        "    fn pave() -> int fails FillError {{\n        return try wait world.fill({BOX}, with: @base:stone)\n    }}\n"
    ));
    assert!(errors(&src).contains(&"P0807"), "{:?}", errors(&src));
    // A match over a fill whose arm waits: nowhere to come back to.
    let src = mason(&format!(
        "    fn pave() {{
        match wait world.fill({BOX}, with: @base:stone) {{
            n: int => {{ wait 1s }}
            else => {{ return }}
        }}
    }}
"
    ));
    assert!(errors(&src).contains(&"P0811"), "{:?}", errors(&src));
}

#[test]
fn a_fill_links_onto_the_engines_fill_and_pauses_on_its_end() {
    let src = mason(&format!(
        "    fn pave() {{\n        let n = wait world.fill({BOX}, with: @base:stone) ?? 0\n        block.count = min(max(n, 0), 15)\n    }}\n\n    on use(player: Player) {{\n        start pave()\n    }}\n"
    ));
    let fills = linked(built(&src));
    let imports: Vec<String> = fills
        .pir
        .imports
        .iter()
        .map(|i| format!("{}#{}", i.module, i.name))
        .collect();
    for want in ["#pause-on", "#asset-id", "#default-value"] {
        assert!(
            imports.iter().any(|i| i.ends_with(want)),
            "{want} in {imports:#?}"
        );
    }
    // The engine's fill, or its edit of areas where it has one [TIER-2 A6].
    assert!(
        imports
            .iter()
            .any(|i| i.ends_with("#fill") || i.ends_with("#edit-area")),
        "a fill in {imports:#?}"
    );
    // A mod that doesn't fill imports no fill.
    let plain = mason(
        "    fn rest() {\n        wait 1s\n    }\n\n    on use(player: Player) {\n        start rest()\n    }\n",
    );
    let rests = linked(built(&plain));
    assert!(
        !rests
            .pir
            .imports
            .iter()
            .any(|i| i.name == "fill" || i.name == "edit-area"),
        "no fill without one"
    );
}
