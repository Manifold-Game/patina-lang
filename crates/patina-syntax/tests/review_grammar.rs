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

/// D63: `??` after a wait is what the wait gives, in every form. The tree parser read
/// `wait until a ?? b` and `wait x, at_most: 5s ?? return` as `??` inside the wait's
/// operand, and `wait x ?? y` as outside it.
#[test]
fn or_else_after_a_wait_is_what_the_wait_gives() {
    let p = clean(
        "component W {
    fn f(x: int, a: bool, b: bool) {
        let v = wait x ?? return
        let w = wait until a ?? b
        let u = wait x, at_most: 5s ?? return
        let t = wait (x ?? 1)
    }
}
",
    );
    let all = p.tree.descendants();
    // Each `??` but the last is outside a wait, with the wait on its left.
    let or_else: Vec<_> = all
        .iter()
        .filter(|n| n.kind == K::BinaryExpr && n.tokens().any(|t| t.text == "??"))
        .collect();
    assert_eq!(or_else.len(), 4);
    let left_is_wait: Vec<bool> = or_else
        .iter()
        .map(|n| n.nodes().next().is_some_and(|l| l.kind == K::WaitExpr))
        .collect();
    assert_eq!(left_is_wait, [true, true, true, false]);
}

/// crossmod-1 I (X6): `deprecated("why")` before an item or a member, on its line or
/// the one before, is read into what it marks, which stays `pub`.
#[test]
fn x6_deprecated_marks_the_item_or_member_after_it() {
    let src = "deprecated(\"use `Lack`\") pub enum Short { empty }

deprecated(\"use `Stock`\")
pub component Ledger {
    deprecated(\"use `count`\") pub fn tally() -> int => 1
    deprecated() pub event emptied()
    deprecated(\"gone soon\")
    pub var held = 0
}
";
    let p = clean(src);
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    let e = sf.enums().next().unwrap();
    assert!(e.is_pub());
    assert_eq!(ast::deprecation(e.syntax()).as_deref(), Some("use `Lack`"));
    let c = sf.kind_items().next().unwrap();
    assert!(c.is_pub());
    assert_eq!(ast::deprecation(c.syntax()).as_deref(), Some("use `Stock`"));
    let marks: Vec<(bool, Option<String>)> = c
        .members()
        .map(|m| {
            let node = match m {
                ast::Member::Fn(f) => f.syntax(),
                ast::Member::Event(e) => e.syntax(),
                ast::Member::Var(v) => v.syntax(),
                _ => unreachable!(),
            };
            (ast::has_pub(node), ast::deprecation(node))
        })
        .collect();
    assert_eq!(
        marks,
        [
            (true, Some("use `count`".to_string())),
            (true, Some(String::new())),
            (true, Some("gone soon".to_string())),
        ]
    );
    // Unmarked, nothing is read as one.
    let plain = clean("pub enum Short { empty }\n");
    let sf = ast::SourceFile::cast(&plain.tree).unwrap();
    assert_eq!(ast::deprecation(sf.enums().next().unwrap().syntax()), None);
}

#[test]
fn x6_deprecated_without_its_closing_paren_is_an_error() {
    let p = parse_file("deprecated(\"why\" pub enum Short { empty }\n");
    assert!(!p.errors.is_empty());
    assert_eq!(
        p.tree.text(),
        "deprecated(\"why\" pub enum Short { empty }\n"
    );
}

/// `internal fn` (the owner, 2026-11-21): `internal` is a keyword only before `fn`,
/// where it takes `pub`'s place; anywhere else it is a name.
#[test]
fn internal_is_a_keyword_only_before_fn() {
    let src = "pub component Happenings {
    var internal = 0

    internal fn tell(n: int) {
        internal += n
    }

    deprecated(\"use `tell`\") internal fn say() {
        tell(internal)
    }

    pub fn count() -> int => internal
}
";
    let p = clean(src);
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    let c = sf.kind_items().next().unwrap();
    let fns: Vec<(String, bool, bool)> = c
        .members()
        .filter_map(|m| match m {
            ast::Member::Fn(f) => {
                Some((f.name().unwrap().text.clone(), f.is_internal(), f.is_pub()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        fns,
        [
            ("tell".to_string(), true, false),
            ("say".to_string(), true, false),
            ("count".to_string(), false, true),
        ]
    );
    // `pub` and `internal` together is an error, and the source is kept.
    let both = "component C {\n    pub internal fn tell() {\n    }\n}\n";
    let p = parse_file(both);
    assert_eq!(p.tree.text(), both);
    assert!(
        p.errors
            .iter()
            .any(|e| e.message.contains("`pub` or `internal`")),
        "{:?}",
        p.errors
    );
}

/// crossmod-1 O (X5): `if mod name { … } else { … }` is an `if` whose condition is a
/// dependency; `mod` is a name anywhere else.
#[test]
fn x5_if_mod_is_an_if_on_a_dependency() {
    let p = clean(
        "component C {
    var mod = 0

    on use() {
        if mod pumps {
            mod += 1
        } else {
            mod = 2
        }
        if mod > 1 {
            mod = 0
        }
    }
}
",
    );
    let ifs: Vec<_> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::IfStmt::cast)
        .collect();
    assert_eq!(ifs.len(), 2);
    assert_eq!(ifs[0].if_mod().map(|t| t.text.as_str()), Some("pumps"));
    assert!(ifs[0].cond().is_none());
    assert!(ifs[0].else_branch().is_some());
    assert_eq!(ifs[1].if_mod(), None);
    assert!(ifs[1].cond().is_some());
}

/// crossmod-1 T (C2, X3): `entity.Hot?` asks for the thing of a trait on an entity:
/// the `?` glued to the name is the field's. `x?.y` and `a ?? b` are as they were.
#[test]
fn x3_a_trait_asked_of_an_entity() {
    let p = clean(
        "component C {
    var n = 0

    on use() {
        if let h = entity.Hot? {
            n = 1
        }
        n = entity.count ?? 0
    }
}
",
    );
    let asked: Vec<_> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::Expr::cast)
        .filter(|e| matches!(e.kind(), ast::ExprKind::Asked { .. }))
        .collect();
    assert_eq!(asked.len(), 1);
    let ast::ExprKind::Asked { name, .. } = asked[0].kind() else {
        unreachable!()
    };
    assert_eq!(name.map(|t| t.text.as_str()), Some("Hot"));
}

/// X6: `deprecated("…")` marks a struct's field and a trait's function too, on its
/// line or the line before.
#[test]
fn x6_deprecated_marks_a_struct_field_and_a_trait_function() {
    let src = "pub struct Crate {
    deprecated(\"use `items`\")
    count: int = 0
    items: int = 0
}

pub trait Freezable {
    deprecated(\"use `chill`\") fn freeze(length: time) acts
    fn chill(length: time) acts
    deprecated() fn thaw() => 0
}
";
    let p = clean(src);
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    let s = sf.structs().next().unwrap();
    let fields: Vec<(String, Option<String>)> = s
        .fields()
        .map(|f| (f.name().unwrap().text.clone(), ast::deprecation(f.syntax())))
        .collect();
    assert_eq!(
        fields,
        [
            ("count".to_string(), Some("use `items`".to_string())),
            ("items".to_string(), None),
        ]
    );
    let t = sf.traits().next().unwrap();
    let fns: Vec<(String, Option<String>)> = t
        .fns()
        .map(|f| (f.name().unwrap().text.clone(), ast::deprecation(f.syntax())))
        .collect();
    assert_eq!(
        fns,
        [
            ("freeze".to_string(), Some("use `chill`".to_string())),
            ("chill".to_string(), None),
            ("thaw".to_string(), Some(String::new())),
        ]
    );
}
