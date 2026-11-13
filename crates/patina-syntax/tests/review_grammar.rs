//! Review 2026-11-11: valid code the parser refused and invalid code it took.
//!
//! SY7: grammar.md says `type = base_type [ '?' ]`, with the `with` list inside
//! `base_type`: the `?` comes last. The parser took it before `with`, so
//! `Entity with Counter?` was five errors and `Entity? with Counter` built.

use patina_syntax::{Parse, SyntaxKind as K, ast, parse_file};

fn clean(src: &str) -> Parse {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(p.errors.is_empty(), "{src}\n{:?}", p.errors);
    p
}

/// Every type in the file: its name, whether it is optional, and its `with` list.
fn types(p: &Parse) -> Vec<(String, bool, Vec<String>)> {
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

fn ty(name: &str, optional: bool, with: &[&str]) -> (String, bool, Vec<String>) {
    (
        name.to_string(),
        optional,
        with.iter().map(|w| w.to_string()).collect(),
    )
}

fn count(p: &Parse, kind: K) -> usize {
    p.tree
        .descendants()
        .iter()
        .filter(|n| n.kind == kind)
        .count()
}

#[test]
fn sy7_the_question_mark_comes_after_the_with_list() {
    let p = clean(
        "component Counter {\n    fn f(who: Entity with Counter?) { }\n    on use(by: Player) { }\n}\n",
    );
    assert_eq!(
        types(&p),
        [ty("Entity", true, &["Counter"]), ty("Player", false, &[])]
    );

    let p = clean(
        "component C {\n    fn f(a: Entity with A, B?, b: int?, c: Entity with A) -> Entity with A? { }\n}\n",
    );
    assert_eq!(
        types(&p),
        [
            ty("Entity", true, &["A", "B"]),
            ty("int", true, &[]),
            ty("Entity", false, &["A"]),
            ty("Entity", true, &["A"]),
        ]
    );

    // Wherever a type is written: a `let`, an `if let`, a `needs`, a field.
    let p = clean(
        "struct S {\n    target: Entity with Health?\n}\ncomponent C {\n    needs other: Thing?\n    on use() {\n        let t: Entity with Effects? = find()\n        if let u: Entity with Effects = t { }\n    }\n}\n",
    );
    assert_eq!(
        types(&p),
        [
            ty("Entity", true, &["Health"]),
            ty("Thing", true, &[]),
            ty("Entity", true, &["Effects"]),
            ty("Entity", false, &["Effects"]),
        ]
    );
}

#[test]
fn sy7_a_question_mark_before_with_is_one_error_that_says_where_it_goes() {
    let src = "component Counter {\n    fn f(who: Entity? with Counter, n: int) { inside() }\n    on use(by: Player) { }\n}\n";
    let p = parse_file(src);
    assert_eq!(p.errors.len(), 1, "{:?}", p.errors);
    let e = &p.errors[0];
    assert_eq!(&src[e.range.start as usize..e.range.end as usize], "?");
    assert!(e.message.contains("after the `with` list"), "{e:?}");
    // It is still read as the type it meant, so nothing after it is lost.
    assert_eq!(
        types(&p),
        [
            ty("Entity", true, &["Counter"]),
            ty("int", false, &[]),
            ty("Player", false, &[])
        ]
    );
    assert_eq!(count(&p, K::Param), 3);
    assert_eq!(count(&p, K::Handler), 1);
    assert_eq!(count(&p, K::Block), 2);
}

#[test]
fn a_trailing_comma_after_a_with_typed_parameter() {
    // Review "below the bar": the `with` list took the comma and then wanted a name.
    let p = clean(
        "component Counter {\n    sync var clicks = 0\n    fn f(\n        a: Entity with Counter,\n    ) { clicks += 1 }\n    fn g(a: Entity with A, B,) { }\n    fn h(a: Entity with A, B?,) { }\n    on use(by: Player) { clicks += 1 }\n}\n",
    );
    assert_eq!(
        types(&p),
        [
            ty("Entity", false, &["Counter"]),
            ty("Entity", false, &["A", "B"]),
            ty("Entity", true, &["A", "B"]),
            ty("Player", false, &[]),
        ]
    );
    assert_eq!(count(&p, K::Param), 4);
}
