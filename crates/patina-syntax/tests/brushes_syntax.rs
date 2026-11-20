//! Rung 16 (the scatter brush): what the tree parser reads that it did not.
//!
//! - `brush ScatterTrees { … }`: editor code with a component's members [E1].
//! - `gizmo for Hinge { … }`: handles for a component, with a component's members
//!   [E1, E5].
//! - `0.0..0.2`, `1..8`, `0..100 step 5` as a setting's type [E6].
//! - `brush` and `gizmo` stay names anywhere else.

use patina_syntax::{Mode, Parse, SyntaxKind as K, ast, parse, parse_file};

fn clean(src: &str) -> Parse {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(p.errors.is_empty(), "{src}\n{:?}", p.errors);
    // The old recogniser reads it too.
    if let Err(e) = parse(src, Mode::File) {
        panic!("the recogniser: {}:{}: {}\n{src}", e.line, e.col, e.message);
    }
    p
}

/// The tree parser alone: the old recogniser (for the gap report) reserves `brush`
/// and reads no modifier before these items.
fn tree_only(src: &str) -> Parse {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(p.errors.is_empty(), "{src}\n{:?}", p.errors);
    p
}

fn count(p: &Parse, kind: K) -> usize {
    p.tree
        .descendants()
        .iter()
        .filter(|n| n.kind == kind)
        .count()
}

fn member_kinds<'a>(members: impl Iterator<Item = ast::Member<'a>>) -> Vec<&'static str> {
    members
        .map(|m| match m {
            ast::Member::Var(_) => "var",
            ast::Member::Setting(_) => "let",
            ast::Member::Handler(_) => "on",
            ast::Member::Needs(_) => "needs",
            ast::Member::Event(_) => "event",
            ast::Member::Fn(_) => "fn",
            ast::Member::Upgrade(_) => "upgrade",
        })
        .collect()
}

#[test]
fn the_examples_scripts_and_their_mistakes_parse() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/scripts");
    for (name, brushes, gizmos) in [
        ("10-scatter-brush/scatter_trees.pta", 1, 0),
        ("10-scatter-brush/strata.pta", 1, 0),
        ("10-scatter-brush/hinge_gizmo.pta", 0, 1),
        ("10-scatter-brush/mistakes/s1.pta", 1, 0),
        ("10-scatter-brush/mistakes/s2.pta", 1, 0),
        ("10-scatter-brush/mistakes/s3.pta", 0, 1),
    ] {
        let src = std::fs::read_to_string(dir.join(name)).unwrap();
        let p = parse_file(&src);
        assert_eq!(p.tree.text(), src, "{name}");
        assert!(p.errors.is_empty(), "{name}: {:?}", p.errors);
        assert_eq!(count(&p, K::BrushItem), brushes, "{name}");
        assert_eq!(count(&p, K::GizmoItem), gizmos, "{name}");
        assert_eq!(count(&p, K::Component), 0, "{name}");
        if let Err(e) = parse(&src, Mode::File) {
            panic!(
                "the recogniser, {name}: {}:{}: {}",
                e.line, e.col, e.message
            );
        }
    }
}

#[test]
fn a_brush_is_an_item_with_a_components_members() {
    let p = clean(
        "brush Strata {\n    let bands: [Block] = [@base:stone]\n    let thickness: 1..8 = 3\n\n    on stroke(area: BrushArea) {\n        edit.set(area.cells[0], @base:stone)\n    }\n\n    fn cell(at: BlockPos, now: Block) -> Block? {\n        return none\n    }\n}\n",
    );
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    let brushes: Vec<ast::BrushItem<'_>> = sf.brushes().collect();
    assert_eq!(brushes.len(), 1);
    assert_eq!(sf.components().count(), 0);
    let b = brushes[0];
    assert_eq!(b.name().unwrap().text, "Strata");
    assert_eq!(b.keyword().unwrap().text, "brush");
    assert!(b.modifier().is_none());
    assert!(b.traits().is_empty());
    assert_eq!(member_kinds(b.members()), ["let", "let", "on", "fn"]);
}

#[test]
fn a_gizmo_names_its_component_and_has_a_components_members() {
    // `doors.Gate`: a dependency's component [X1]. The old recogniser reads only a
    // plain type name after `for`, so this one is read by the tree parser alone.
    let src = "gizmo for Hinge {\n    on draw(selected: bool) {\n        if selected { draw.label(\"x\", at: .up) }\n    }\n\n    fn radius() -> distance => 1m\n}\n\ngizmo for doors.Gate {\n}\n";
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    let gizmos: Vec<ast::GizmoItem<'_>> = sf.gizmos().collect();
    assert_eq!(gizmos.len(), 2);
    let g = gizmos[0];
    assert_eq!(g.keyword().unwrap().text, "gizmo");
    assert!(g.modifier().is_none());
    assert_eq!(g.target().unwrap().name().unwrap().text, "Hinge");
    assert_eq!(member_kinds(g.members()), ["on", "fn"]);
    let gate = gizmos[1].target().unwrap();
    assert_eq!(gate.qualifier().unwrap().text, "doors");
    assert_eq!(gate.name().unwrap().text, "Gate");
}

#[test]
fn a_modifier_before_either_is_kept_for_the_checker() {
    let p = tree_only("pub brush A {\n}\n\nclient gizmo for B {\n}\n");
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    assert_eq!(sf.brushes().next().unwrap().modifier().unwrap().text, "pub");
    assert_eq!(
        sf.gizmos().next().unwrap().modifier().unwrap().text,
        "client"
    );
}

/// A setting's range type: low, high and step, as written.
fn range_of(src: &str) -> (String, String, Option<String>, String) {
    let p = clean(src);
    let setting = p
        .tree
        .descendants()
        .into_iter()
        .find_map(ast::SettingMember::cast)
        .unwrap();
    let r = setting.ty().unwrap().range_type().unwrap();
    assert!(setting.ty().unwrap().name().is_none());
    (
        r.low().unwrap().0.text(),
        r.high().unwrap().0.text(),
        r.step().map(|e| e.0.text()),
        setting.init().unwrap().0.text(),
    )
}

#[test]
fn a_range_is_a_settings_type_with_its_notches() {
    let one = |src: &str| range_of(&format!("component C {{\n    {src}\n}}\n"));
    assert_eq!(
        one("let density: 0.0..0.2 = 0.02         // a slider"),
        ("0.0".into(), "0.2".into(), None, "0.02".into())
    );
    assert_eq!(
        one("let thickness: 1..8 = 3"),
        ("1".into(), "8".into(), None, "3".into())
    );
    assert_eq!(
        one("let size: 0..100 step 5 = 20"),
        ("0".into(), "100".into(), Some("5".into()), "20".into())
    );
    assert_eq!(
        one("let turn: 0deg..360deg step 15deg = 0deg"),
        (
            "0deg".into(),
            "360deg".into(),
            Some("15deg".into()),
            "0deg".into()
        )
    );
    assert_eq!(
        one("let lean: -1.0..1.0 step 0.25 = 0.0"),
        (
            "-1.0".into(),
            "1.0".into(),
            Some("0.25".into()),
            "0.0".into()
        )
    );
    // Each end binds tighter than `..`: `1..2 + 3` ends at `2 + 3`.
    assert_eq!(
        one("let n: 1..2 + 3 = 1"),
        ("1".into(), "2 + 3".into(), None, "1".into())
    );
}

#[test]
fn a_range_type_with_no_high_end_is_an_error() {
    let p = parse_file("component C {\n    let n: 1.. = 1\n}\n");
    assert!(!p.errors.is_empty());
    assert_eq!(p.tree.text(), "component C {\n    let n: 1.. = 1\n}\n");
}

#[test]
fn brush_and_gizmo_stay_names_elsewhere() {
    let p = tree_only(
        "component Painter {\n    var brush = 1\n    let gizmo = 2\n\n    on use(player: Player) {\n        let size = brush + gizmo\n        brush = size\n    }\n}\n",
    );
    assert_eq!(count(&p, K::BrushItem), 0);
    assert_eq!(count(&p, K::GizmoItem), 0);
    assert_eq!(count(&p, K::Component), 1);
}
