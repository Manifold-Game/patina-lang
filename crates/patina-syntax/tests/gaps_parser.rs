//! Decided syntax the tree parser refused (verification 2026-12-04, gaps/parser):
//! a bare `return` after `??` inside brackets, a `with` list before another
//! parameter, type aliases [F12, F16] and a `for` loop's type filter [M8].

use patina_syntax::{Parse, SyntaxKind as K, ast, parse_file};

fn clean(src: &str) -> Parse {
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

/// A type as written: its name, whether it is optional, and its `with` list.
type Written = (String, bool, Vec<String>);

/// Every type in the file.
fn types(p: &Parse) -> Vec<Written> {
    p.tree
        .descendants()
        .into_iter()
        .filter_map(ast::TypeRef::cast)
        .map(|t| {
            (
                t.name().map(|n| n.text.clone()).unwrap_or_default(),
                t.optional(),
                t.with().into_iter().map(|w| w.text.clone()).collect(),
            )
        })
        .collect()
}

fn ty(name: &str, optional: bool, with: &[&str]) -> Written {
    (
        name.to_string(),
        optional,
        with.iter().map(|w| w.to_string()).collect(),
    )
}

#[test]
fn a_bare_return_after_or_else_ends_at_its_bracket() {
    let p = clean(
        "component C {\n    fn f(n: int?) {\n        g(n ?? return)\n        let xs = [n ?? return, 2]\n        g(n ?? return, by: 1)\n        g(n ?? continue)\n        g(n ?? break)\n        g(n ?? return 3)\n    }\n}\n",
    );
    assert_eq!(count(&p, K::ReturnStmt), 4);
    assert_eq!(count(&p, K::ContinueStmt), 1);
    assert_eq!(count(&p, K::BreakStmt), 1);
    // The last `return` gives a value; the others none.
    let with_value = p
        .tree
        .descendants()
        .into_iter()
        .filter(|n| n.kind == K::ReturnStmt && n.node(K::Literal).is_some())
        .count();
    assert_eq!(with_value, 1);
}

#[test]
fn a_with_list_ends_before_the_next_parameter() {
    let p = clean(
        "component C {\n    fn chill(target: Entity with Effects, for length: time) { }\n    fn hit(a: Entity with A, B, by: Player, sum amount: int) { }\n    fn last(a: Entity with A, B,) { }\n}\n",
    );
    assert_eq!(
        types(&p),
        [
            ty("Entity", false, &["Effects"]),
            ty("time", false, &[]),
            ty("Entity", false, &["A", "B"]),
            ty("Player", false, &[]),
            ty("int", false, &[]),
            ty("Entity", false, &["A", "B"]),
        ]
    );
    let labels: Vec<Vec<String>> = p
        .tree
        .descendants()
        .into_iter()
        .filter(|n| n.kind == K::Param)
        .map(|n| {
            n.nodes()
                .filter(|x| x.kind == K::Name)
                .filter_map(|x| x.token_kind(K::Ident))
                .map(|t| t.text.clone())
                .collect()
        })
        .collect();
    assert_eq!(
        labels,
        [
            vec!["target"],
            vec!["for", "length"],
            vec!["a"],
            vec!["by"],
            // A function's parameter: a word before its name is its label (A2); the
            // checker refuses the host's `sum` there (P0496).
            vec!["sum", "amount"],
            vec!["a"],
        ]
    );
}

#[test]
fn type_aliases_name_a_type_and_its_components() {
    let p = clean(
        "pub type Critter = Entity with Stats, Brain\ntype StoneCritter = Critter with Stone\ntype Maybe = Critter?\ntype Freezable = Entity with Effects, Health, Temperature, Physics\n\ncomponent C {\n    var type = 3\n}\n",
    );
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    let aliases: Vec<(String, bool, Written)> = sf
        .type_aliases()
        .map(|a| {
            let t = a.ty().unwrap();
            (
                a.name().unwrap().text.clone(),
                a.is_pub(),
                (
                    t.name().unwrap().text.clone(),
                    t.optional(),
                    t.with().into_iter().map(|w| w.text.clone()).collect(),
                ),
            )
        })
        .collect();
    assert_eq!(
        aliases,
        [
            (
                "Critter".to_string(),
                true,
                ty("Entity", false, &["Stats", "Brain"])
            ),
            (
                "StoneCritter".to_string(),
                false,
                ty("Critter", false, &["Stone"])
            ),
            ("Maybe".to_string(), false, ty("Critter", true, &[])),
            (
                "Freezable".to_string(),
                false,
                ty(
                    "Entity",
                    false,
                    &["Effects", "Health", "Temperature", "Physics"]
                )
            ),
        ]
    );
    // `type` is no keyword: a var may be called it.
    assert_eq!(count(&p, K::VarMember), 1);
}

#[test]
fn where_is_never_part_of_a_type_alias() {
    let src = "type Stony = Entity with Stats where it.Stats.element == .stone\ncomponent C { }\n";
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert_eq!(
        p.errors
            .iter()
            .map(|e| e.message.as_str())
            .collect::<Vec<_>>(),
        [
            "a type alias names a type and its components, never a value filter: put `where` on a match arm, or test the value with `if`"
        ]
    );
    assert_eq!(&src[p.errors[0].range.start as usize..][..5], "where");
    // The component after it is read.
    assert_eq!(count(&p, K::KindItem), 1);
}

#[test]
fn a_for_loop_filters_by_a_type() {
    let p = clean(
        "component C {\n    on use() {\n        for foe: Entity with Effects in entities {\n            foe.Effects.clear()\n        }\n        for n in [1, 2] { }\n    }\n}\n",
    );
    let fors: Vec<(String, Option<Written>)> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::ForStmt::cast)
        .map(|f| {
            (
                f.name().unwrap().text.clone(),
                f.filter().map(|t| {
                    (
                        t.name().unwrap().text.clone(),
                        t.optional(),
                        t.with().into_iter().map(|w| w.text.clone()).collect(),
                    )
                }),
            )
        })
        .collect();
    assert_eq!(
        fors,
        [
            ("foe".to_string(), Some(ty("Entity", false, &["Effects"]))),
            ("n".to_string(), None),
        ]
    );
    let first = p
        .tree
        .descendants()
        .into_iter()
        .find_map(ast::ForStmt::cast)
        .unwrap();
    assert!(matches!(
        first.list().map(|l| l.kind()),
        Some(ast::ExprKind::Name(n)) if n.text == "entities"
    ));
}

/// Q39: a struct field marked `any`, a list of refs of which one is enough; `any`
/// stays a name elsewhere, a field named `any` too.
#[test]
fn a_struct_field_is_marked_any() {
    let p = clean(
        "pub struct Quest {\n    any requires_any: [ref Quest] = []\n    requires: [ref Quest] = []\n    any: int = 0\n}\n",
    );
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    let s = sf.structs().next().unwrap();
    let fields: Vec<(String, bool)> = s
        .fields()
        .map(|f| {
            (
                f.name().unwrap().text.clone(),
                f.modifiers().any(|m| m.is("any")),
            )
        })
        .collect();
    assert_eq!(
        fields,
        [
            ("requires_any".to_string(), true),
            ("requires".to_string(), false),
            ("any".to_string(), false),
        ]
    );
}
