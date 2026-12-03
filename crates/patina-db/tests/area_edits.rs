//! TIER-2 A6's edits: `wait world.fill(area, with:, undo: true)` gives an `Edit`,
//! `wait edit.revert()` undoes one, and `wait world.replace(@a, with: @b, in: area)`
//! swaps one kind of block for another, each over any shape. Built against
//! Manifold's real host bundle; their run is the e2e's
//! (`e2e/manifold/tests/area_edits.rs`). Fails without an engine.

mod review_backend_support;

use review_backend_support::*;

const MASON_DEF: &str = r#"Block(
    name: "game:mason",
    properties: [(name: "count", kind: Int(min: 0, max: 15), default: 0)],
    traits: { "manifold:usable": true },
)"#;

fn mason(members: &str) -> String {
    format!("block Mason {{\n{members}}}\n")
}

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

/// A builder on the realm: each second, in turn, it fills a sphere it can undo and
/// keeps the edit, replaces stone with glass in a column, then undoes the fill.
const BUILDER: &str = "component Builder {
    var kept: Edit? = none
    var cells = 0
    var phase = 0

    fn pave() {
        let edit = wait world.fill(Area.sphere(BlockPos(x: 0, y: 70, z: 0), radius: 2), with: @base:stone, undo: true) ?? return
        cells = edit.changed
        kept = edit
    }

    fn swap() {
        let n = wait world.replace(@base:stone, with: @base:glass, in: Area.column(BlockPos(x: 0, y: 68, z: 0), radius: 1, height: 4)) ?? 0
        cells += 100 * n
    }

    fn unpave() {
        if let edit = kept {
            let back = wait edit.revert() ?? 0
            cells += 10000 * back
            kept = none
        }
    }

    on every 1s {
        phase += 1
        if phase == 1 { start pave() }
        if phase == 2 { start swap() }
        if phase == 3 { start unpave() }
    }
}
";

fn undoer() -> String {
    BUILDER.to_string()
}

#[test]
fn an_undone_fill_gives_its_edit_and_a_revert_takes_it() {
    assert_eq!(errors(&undoer()), Vec::<&str>::new());
}

#[test]
fn an_edit_is_waited_and_its_failure_handled() {
    for (body, code) in [
        // Not waited: an edit takes ticks.
        (
            "let n = world.replace(@base:stone, with: @base:glass, in: Area.box(block.position, to: block.position)) ?? 0",
            "P0824",
        ),
        // Not handled.
        (
            "let n = wait world.replace(@base:stone, with: @base:glass, in: Area.box(block.position, to: block.position))",
            "P0703",
        ),
        // `undo:` worked out at run time: what the wait gives is not known.
        (
            "let u = block.count > 0\n        let n = wait world.fill(Area.box(block.position, to: block.position), with: @base:stone, undo: u) ?? 0",
            "P0889",
        ),
        // Without `undo: true` the fill gives a count, not an edit.
        (
            "let e = wait world.fill(Area.box(block.position, to: block.position), with: @base:stone) ?? return\n        let c = e.changed",
            "P0205",
        ),
    ] {
        let src = mason(&format!("    fn pave() {{\n        {body}\n    }}\n"));
        let got = errors(&src);
        assert!(got.iter().any(|e| e.starts_with(code)), "`{body}`: {got:?}");
    }
    // A revert, not waited.
    let src = "component Builder {
    var kept: Edit? = none

    fn unpave() {
        if let edit = kept {
            let n = edit.revert() ?? 0
        }
    }
}
";
    assert!(errors(src).contains(&"P0824"), "{:?}", errors(src));
}

#[test]
fn edits_link_onto_the_engines_edit_of_areas() {
    let linked = linked(built(&undoer()));
    let imports: Vec<String> = linked
        .pir
        .imports
        .iter()
        .map(|i| format!("{}#{}", i.module, i.name))
        .collect();
    // An engine that edits areas: its edit and its revert; else its fill.
    let wide = imports.iter().any(|i| i.ends_with("#edit-area"));
    if wide {
        for want in ["#edit-area", "#revert", "#pause-on"] {
            assert!(
                imports.iter().any(|i| i.ends_with(want)),
                "{want} in {imports:#?}"
            );
        }
    } else {
        // An engine of boxes alone: the fill it has, a shape refused at the call.
        assert!(imports.iter().any(|i| i.ends_with("#fill")), "{imports:#?}");
    }
}
