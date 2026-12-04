//! Editor code checked [E1 to E7] (rung 16, stage 3): a `brush` and a `gizmo for`,
//! their members and events, and what their code may do. The ladder's s1 to s3 are
//! here too, with the exact words. Fails without an engine.

mod review_sema_support;
use review_sema_support::{Out, alone, build, read};

/// The scatter example's brush, alone.
fn scatter() -> String {
    read("examples/scripts/10-scatter-brush/scatter_trees.pta")
}

fn strata() -> String {
    read("examples/scripts/10-scatter-brush/strata.pta")
}

/// Script 1's Hinge, with a `var swing` the running game turns: what s3 drags.
const HINGE: &str = "component Hinge {
    let pivot = entity.model.part(\"hinge\")
    let open_angle = 90deg
    var swing = 0deg
    var open = false
}
";

fn gizmo(body: &str) -> Option<Out> {
    build(&[
        ("scripts/hinge.pta", HINGE),
        (
            "scripts/gizmo.pta",
            &format!("gizmo for Hinge {{\n{body}\n}}\n"),
        ),
    ])
}

/// The errors' codes, warnings left out.
fn codes(o: &Out) -> Vec<&'static str> {
    o.codes()
}

#[test]
fn the_examples_brushes_check() {
    for src in [scatter(), strata()] {
        let Some(o) = alone(&src) else { return };
        assert!(o.errors().is_empty(), "{:#?}", o.errors());
    }
}

#[test]
fn the_examples_gizmo_checks_beside_script_1s_hinge() {
    let Some(o) = build(&[
        (
            "scripts/hinge.pta",
            &read("examples/scripts/01-door/hinge.pta"),
        ),
        (
            "scripts/hinge_gizmo.pta",
            &read("examples/scripts/10-scatter-brush/hinge_gizmo.pta"),
        ),
    ]) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:#?}", o.errors());
}

#[test]
fn s3_with_script_1s_hinge_names_the_var() {
    let Some(o) = build(&[
        (
            "scripts/hinge.pta",
            &read("examples/scripts/01-door/hinge.pta"),
        ),
        (
            "scripts/s3.pta",
            &read("examples/scripts/10-scatter-brush/mistakes/s3.pta"),
        ),
    ]) else {
        return;
    };
    // s3 alone: the var's type (a bool, not an angle) isn't said again.
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0948", 8, "open"));
    assert_eq!(e.fix, "Set open_angle");
}

#[test]
fn s1_a_brush_edits_through_its_stroke() {
    let Some(o) = alone(&read("examples/scripts/10-scatter-brush/mistakes/s1.pta")) else {
        return;
    };
    let e = o.errors()[0].clone();
    assert_eq!(
        (e.code, e.line, e.token.as_str()),
        ("P0946", 16, "set_block")
    );
    assert_eq!(e.message, "In a brush, edits go to the stroke: `edit.`");
    assert_eq!(
        e.help,
        "Then the whole stroke previews before you let go, commits as one change, and undoes in one step."
    );
    assert_eq!(e.fix, "Use edit.set");
}

#[test]
fn s2_cell_only_works_things_out() {
    let Some(o) = alone(&read("examples/scripts/10-scatter-brush/mistakes/s2.pta")) else {
        return;
    };
    let e = o.errors()[0].clone();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0947", 9, "edit"));
    assert_eq!(
        e.message,
        "`cell` only works things out: return the new block instead."
    );
    assert_eq!(
        e.help,
        "It runs on thousands of cells at once, in any order, so it can't change anything itself."
    );
    // `edit.set` of the cell's own position is `return` of the block.
    assert_eq!(e.fix, "Return the block");
    assert_eq!(o.errors().len(), 1, "{:#?}", o.errors());
    assert!(
        o.fixed()
            .contains("if now == @manifold:air { return @base:glass; return none }"),
        "{}",
        o.fixed()
    );
}

#[test]
fn s3_a_handle_sets_a_setting_never_state() {
    let Some(o) = gizmo(
        "    on draw(selected: bool) {
        let at = pivot.position
        handle.arc(around: at, axis: .up, from: 0deg, to: open_angle, radius: 1m)
            .drag(sets: swing, snap: 15deg)
    }",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0948", 5, "swing"));
    assert_eq!(
        e.message,
        "Handles set settings (`let`), and `swing` is state (`var`)."
    );
    assert_eq!(
        e.help,
        "State belongs to the running game. Handles change what a designer would type in the inspector."
    );
    assert_eq!(e.fix, "Set open_angle");
}

#[test]
fn a_gizmo_reads_its_components_settings_and_entity_and_draws() {
    let Some(o) = gizmo(
        "    on draw(selected: bool) {
        let at = entity.model.part(\"hinge\").position
        handle.arc(around: at, axis: .up, from: 0deg, to: open_angle, radius: 1m)
            .drag(sets: open_angle, snap: 15deg)
        if selected {
            draw.label(\"{open_angle}\", at: at + 1.2m * .up)
        }
    }",
    ) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:#?}", o.errors());
}

#[test]
fn what_a_gizmo_may_not_do() {
    // `sets:` names a setting, not an expression or nothing at all.
    let Some(o) = gizmo(
        "    on draw(selected: bool) {
        handle.arc(around: pivot.position, axis: .up, from: 0deg, to: open_angle, radius: 1m)
            .drag(sets: open_angle * 2, snap: 15deg)
    }",
    ) else {
        return;
    };
    assert_eq!(codes(&o), ["P0952"]);
    // It changes no state, and has no settings of its own.
    let Some(o) = gizmo(
        "    let reach = 2m
    on draw(selected: bool) {
        open = true
    }",
    ) else {
        return;
    };
    assert_eq!(codes(&o), ["P0940", "P0950"]);
    // It hears only `on draw`, and doesn't wait.
    let Some(o) = gizmo("    on use(other) {\n    }") else {
        return;
    };
    assert_eq!(codes(&o), ["P0941"]);
    let Some(o) = gizmo("    on draw(selected: bool) {\n        wait 1s\n    }") else {
        return;
    };
    assert!(codes(&o).contains(&"P0951"), "{:#?}", o.errors());
    // Its component is one of the mod's.
    let Some(o) = alone("gizmo for Door {\n    on draw(selected: bool) {\n    }\n}\n") else {
        return;
    };
    assert_eq!(codes(&o), ["P0945"]);
}

#[test]
fn a_brush_hears_on_stroke_or_answers_cells() {
    let Some(o) = alone("brush Empty {\n    let size = 2\n}\n") else {
        return;
    };
    assert_eq!(codes(&o), ["P0943"]);
    let Some(o) = alone(
        "brush Both {
    on stroke(area: BrushArea) {
    }
    fn cell(at: BlockPos, now: Block) -> Block? {
        return none
    }
}
",
    ) else {
        return;
    };
    assert_eq!(codes(&o), ["P0943"]);
    let Some(o) = alone(
        "brush Wrong {
    fn cell(at: BlockPos) -> Block {
        return @base:stone
    }
}
",
    ) else {
        return;
    };
    assert_eq!(codes(&o), ["P0944"]);
    // A `cell` brush's own mask narrows where it paints [E3; brush-mask].
    let Some(o) = alone(
        "brush Masked {
    fn cell(at: BlockPos, now: Block) -> Block? {
        return none
    }
    fn mask(at: BlockPos, now: Block) -> bool {
        return true
    }
}
",
    ) else {
        return;
    };
    assert_eq!(codes(&o), Vec::<&str>::new());
}

/// A brush's own `fn mask` [E3; brush-mask]: a `cell` brush's, of `cell`'s shape but
/// giving a `bool`, under `cell`'s rules; an `on stroke` brush has none.
#[test]
fn a_cell_brushs_own_mask_follows_cells_rules() {
    // Beside `on stroke`: P0953, at the mask, with the stroke's handler.
    let Some(o) = alone(
        "brush Swept {
    on stroke(area: BrushArea) {
    }
    fn mask(at: BlockPos, now: Block) -> bool {
        return true
    }
}
",
    ) else {
        return;
    };
    assert_eq!(codes(&o), ["P0953"]);
    let e = o.errors()[0].clone();
    assert_eq!((e.line, e.token.as_str()), (4, "mask"));
    assert_eq!(
        e.message,
        "`Swept` hears `on stroke`, which has no `mask`: a mask narrows a `cell` brush"
    );
    // Its shape: `(at: BlockPos, now: Block) -> bool`, not failing.
    for shape in [
        "fn mask(at: BlockPos) -> bool",
        "fn mask(at: BlockPos, now: Block) -> Block?",
        "fn mask(at: BlockPos, now: Block) -> bool?",
    ] {
        let Some(o) = alone(&format!(
            "brush Shaped {{
    fn cell(at: BlockPos, now: Block) -> Block? {{
        return none
    }}
    {shape} {{
        return true
    }}
}}
"
        )) else {
            return;
        };
        assert!(codes(&o).contains(&"P0944"), "{shape}: {:?}", codes(&o));
        let e = o.errors().into_iter().find(|e| e.code == "P0944").unwrap();
        assert_eq!(
            e.message, "a brush's `mask` is `fn mask(at: BlockPos, now: Block) -> bool`",
            "{shape}"
        );
    }
    // It reads `at` and `now`, not the world around it.
    let Some(o) = alone(
        "brush Peeked {
    fn cell(at: BlockPos, now: Block) -> Block? {
        return none
    }
    fn mask(at: BlockPos, now: Block) -> bool {
        return world.block_at(at.above) == now
    }
}
",
    ) else {
        return;
    };
    assert_eq!(codes(&o), ["P0954"]);
    assert_eq!(
        o.errors()[0].message,
        "`mask` reads `at` and `now`: reading the world around it isn't built in this compiler yet"
    );
    // It only works things out: `edit` is the stroke's, with `mask`'s words and no
    // `return` fix (that is `cell`'s, which gives a block).
    let Some(o) = alone(
        "brush Edited {
    fn cell(at: BlockPos, now: Block) -> Block? {
        return none
    }
    fn mask(at: BlockPos, now: Block) -> bool {
        edit.set(at: at, block: now)
        return true
    }
}
",
    ) else {
        return;
    };
    let e = o.errors()[0].clone();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0947", 6, "edit"));
    assert_eq!(
        e.message,
        "`mask` only works things out: return whether the brush paints here instead."
    );
    assert_eq!(e.fix, "");
}

/// A brush of only a mask is refused with P0953, at the mask: a mask narrows where a
/// `cell` brush paints, and Enki's own masks stay Lua for now [E3; decisions, "Brush
/// code"]. Not "paints nothing" (P0943), which a brush of neither says.
#[test]
fn a_brush_of_only_a_mask_is_refused_at_its_mask() {
    let Some(o) = alone(
        "brush Bare {
    fn mask(at: BlockPos, now: Block) -> bool {
        return true
    }
}
",
    ) else {
        return;
    };
    assert_eq!(codes(&o), ["P0953"]);
    let e = o.only();
    assert_eq!((e.line, e.token.as_str()), (2, "mask"));
    assert_eq!(
        e.message,
        "`Bare` has only a `mask`: a mask narrows where a `cell` brush paints, and Enki's own masks aren't written in Patina yet"
    );
    // A brush of neither still paints nothing.
    let Some(o) = alone(
        "brush Empty {
    let floor = 60
}
",
    ) else {
        return;
    };
    assert_eq!(codes(&o), ["P0943"]);
}

#[test]
fn what_a_brush_may_not_have_or_do() {
    let Some(o) = alone(
        "pub brush Kept: Freezable {
    var strokes = 0
    on use(other) {
    }
    fn cell(at: BlockPos, now: Block) -> Block? {
        return none
    }
}
",
    ) else {
        return;
    };
    assert_eq!(codes(&o), ["P0930", "P0931", "P0940", "P0941"]);
    // `cell` reads `at` and `now`, not the world around it.
    let Some(o) = alone(
        "brush Peek {
    fn cell(at: BlockPos, now: Block) -> Block? {
        return world.block_at(at.above)
    }
}
",
    ) else {
        return;
    };
    assert_eq!(codes(&o), ["P0954"]);
    // A gizmo's handles are no brush's; a brush's stroke no component's.
    let Some(o) = alone(
        "brush Handled {
    on stroke(area: BrushArea) {
        let h = handle.arc(around: .up, axis: .up, from: 0deg, to: 90deg, radius: 1m)
    }
}
",
    ) else {
        return;
    };
    assert_eq!(codes(&o), ["P0949"]);
    let Some(o) = alone(
        "component Painter {
    fn paint(at: BlockPos) {
        edit.clear(at)
    }
    on stroke(area: BrushArea) {
    }
}
",
    ) else {
        return;
    };
    let c = codes(&o);
    assert!(
        c.contains(&"P0942") && c.contains(&"P0949"),
        "{:#?}",
        o.errors()
    );
}

#[test]
fn a_brushs_lists_are_read_by_index_and_drawn_from() {
    let Some(o) = alone(
        "brush Bands {
    let bands: [Block] = [@base:stone, @base:sandstone]
    fn cell(at: BlockPos, now: Block) -> Block? {
        let first: Block? = bands[0]
        let any: Block = random(from: bands)
        if now == any { return first }
        return bands[at.y % bands.count]
    }
}
",
    ) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:#?}", o.errors());
    // `random(from:)` takes a list by its name; a list is indexed by an `int`.
    let Some(o) = alone(
        "brush Bands {
    let bands: [Block] = [@base:stone, @base:sandstone]
    fn cell(at: BlockPos, now: Block) -> Block? {
        return bands[1.5]
    }
}
",
    ) else {
        return;
    };
    assert!(codes(&o).contains(&"P0301"), "{:#?}", o.errors());
    // Outside a brush a list is indexed the same way [lang-core-2].
    let Some(o) = alone(
        "component Bands {
    let lucky: [int] = [3, 7]
    var n = 0
    on use(other) {
        n = lucky[0] ?? 0
    }
}
",
    ) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:#?}", o.errors());
}

/// Each brush has its own `cell` and functions, as each component has its own: two
/// brushes of one file, and a third in another, each with `cell` and a function
/// `band`, build (a type's functions are one set across its `extend`s; a brush has
/// no type of `self`).
#[test]
fn each_brush_has_its_own_cell_and_functions() {
    let brush = |name: &str| {
        format!(
            "brush {name} {{\n    fn band(y: int) -> Block {{\n        return @base:stone\n    }}\n\n    fn cell(at: BlockPos, now: Block) -> Block? {{\n        return band(at.y)\n    }}\n}}\n"
        )
    };
    let Some(o) = build(&[
        (
            "scripts/two.pta",
            &format!("{}\n{}", brush("Fill"), brush("Flood")),
        ),
        ("scripts/three.pta", &brush("Smear")),
    ]) else {
        return;
    };
    o.clean();
}
