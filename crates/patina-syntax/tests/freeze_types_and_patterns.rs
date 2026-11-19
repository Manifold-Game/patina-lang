//! Rung 8 (the freeze spell): what the tree parser reads that it did not.
//!
//! - `[Type]`, a list of them [T3], wherever a type is read.
//! - `mod.Type`, a dependency's type named by its mod [X1].
//! - `.case(value, _, label: value)`, a case's values under the arm's own names [A3].

use patina_syntax::{Parse, SyntaxKind as K, ast, parse_file};

fn clean(src: &str) -> Parse {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(p.errors.is_empty(), "{src}\n{:?}", p.errors);
    p
}

/// Every type in the file, outermost first, written back as the tree holds it.
fn types(p: &Parse) -> Vec<String> {
    fn show(t: ast::TypeRef<'_>) -> String {
        let mut s = match t.item() {
            Some(item) => format!("[{}]", show(item)),
            None => {
                let name = t.name().map(|n| n.text.clone()).unwrap_or_default();
                match t.qualifier() {
                    Some(q) => format!("{}.{name}", q.text),
                    None => name,
                }
            }
        };
        for w in t.with() {
            s.push_str(" with ");
            s.push_str(&w.text);
        }
        if t.optional() {
            s.push('?');
        }
        s
    }
    p.tree
        .descendants()
        .into_iter()
        .filter_map(ast::TypeRef::cast)
        .map(show)
        .collect()
}

#[test]
fn a_list_type_is_read_wherever_a_type_is() {
    let p = clean(
        "component C {\n    fn f(things: [Freezable], few: [int]?) -> [Entity with Enemy] { }\n    on use() { let all: [[time]] = g() }\n}\n",
    );
    assert_eq!(
        types(&p),
        [
            "[Freezable]",
            "Freezable",
            "[int]?",
            "int",
            "[Entity with Enemy]",
            "Entity with Enemy",
            "[[time]]",
            "[time]",
            "time",
        ]
    );
    // A list type has no name of its own, so nothing reads it as the type `[`.
    let list = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::TypeRef::cast)
        .next()
        .unwrap();
    assert!(list.is_list() && list.name().is_none());
}

#[test]
fn a_type_may_say_its_mod_first() {
    let p = clean(
        "component C {\n    needs belt: beltworks.Conveyor\n    fn f(a: base.Freezable?, b: Entity with Cooldown) { }\n}\n",
    );
    assert_eq!(
        types(&p),
        [
            "beltworks.Conveyor",
            "base.Freezable?",
            "Entity with Cooldown"
        ]
    );
    let first = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::TypeRef::cast)
        .next()
        .unwrap();
    assert_eq!(first.name().unwrap().text, "Conveyor");
    assert_eq!(first.qualifier().unwrap().text, "beltworks");
}

#[test]
fn a_list_type_that_never_closes_is_one_error() {
    let src = "component C {\n    fn f(a: [int) { }\n    fn g() { }\n}\n";
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert_eq!(p.errors.len(), 1, "{:?}", p.errors);
    assert!(
        p.errors[0].message.contains("expected `]`"),
        "{:?}",
        p.errors
    );
    // The function after it is read as written.
    let fns = p
        .tree
        .descendants()
        .iter()
        .filter(|n| n.kind == K::FnMember)
        .count();
    assert_eq!(fns, 2);
}

#[test]
fn list_types_nest_only_so_deep() {
    let deep = format!(
        "component C {{\n    fn f(a: {}int{}) {{ }}\n}}\n",
        "[".repeat(4),
        "]".repeat(4)
    );
    clean(&deep);
    // Far past the bound: the parser says so once and comes back.
    let src = format!(
        "component C {{\n    fn f(a: {}int{}) {{ }}\n}}\n",
        "[".repeat(5_000),
        "]".repeat(5_000)
    );
    let p = parse_file(&src);
    assert_eq!(p.tree.text(), src);
    assert!(
        p.errors[0]
            .message
            .contains("a list type can nest 4 lists deep"),
        "{:?}",
        p.errors.first()
    );
}

/// Each case pattern of the file at the top of an arm: its case, and its values as
/// `label:pattern`, a pattern as written.
fn cases(p: &Parse) -> Vec<(String, Option<Vec<String>>)> {
    p.tree
        .descendants()
        .into_iter()
        .filter(|n| n.kind == K::MatchArm)
        .filter_map(|arm| arm.nodes().find_map(ast::Pattern::cast))
        .filter_map(|pat| match pat.kind() {
            ast::PatternKind::Case(name) => Some((
                name.text.clone(),
                pat.case_values().map(|vs| {
                    vs.iter()
                        .map(|v| {
                            let text = v.pattern.syntax().text().trim().to_string();
                            match v.label {
                                Some(l) => format!("{}:{text}", l.text),
                                None => text,
                            }
                        })
                        .collect()
                }),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_case_pattern_names_its_values() {
    let p = clean(
        "component C {\n    fn f(s: Step) -> int {\n        return match s {\n            .keep(v) => 1\n            .end(_) => 2\n            .item(kind, count: n) => 3\n            .none_of_them() => 4\n            .plain => 5\n            else => 6\n        }\n    }\n}\n",
    );
    let v = |xs: &[&str]| Some(xs.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    assert_eq!(
        cases(&p),
        [
            ("keep".to_string(), v(&["v"])),
            ("end".to_string(), v(&["_"])),
            ("item".to_string(), v(&["kind", "count:n"])),
            ("none_of_them".to_string(), v(&[])),
            ("plain".to_string(), None),
        ]
    );
    // `_` skips a value; a name does not.
    let skipped: Vec<bool> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::Pattern::cast)
        .filter_map(|pat| pat.case_values())
        .flatten()
        .map(|v| v.skipped())
        .collect();
    assert_eq!(skipped, [false, true, false, false]);
}

/// A case's value may be a pattern of its own: a literal, a case, a case with
/// values, labelled or not [C18].
#[test]
fn a_case_value_may_be_a_pattern() {
    let p = clean(
        "component C {\n    fn f(s: Step) -> int {\n        return match s {\n            .keep(1) => 1\n            .go(.fast, steps: -2) => 2\n            .wrap(.inner(x, _), \"north\") => 3\n            .end(why) => 4\n            else => 5\n        }\n    }\n}\n",
    );
    let v = |xs: &[&str]| Some(xs.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    assert_eq!(
        cases(&p),
        [
            ("keep".to_string(), v(&["1"])),
            ("go".to_string(), v(&[".fast", "steps:-2"])),
            ("wrap".to_string(), v(&[".inner(x, _)", "\"north\""])),
            ("end".to_string(), v(&["why"])),
        ]
    );
}

#[test]
fn a_case_value_that_is_no_pattern_is_one_error_and_the_arms_after_it_are_read() {
    let src = "component C {\n    fn f(s: Step) -> int {\n        return match s {\n            .keep(+) => 1\n            .end(why) => 2\n        }\n    }\n}\n";
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert_eq!(p.errors.len(), 1, "{:?}", p.errors);
    assert!(
        p.errors[0]
            .message
            .contains("expected a name for this value, `_` to skip it, or what it must be"),
        "{:?}",
        p.errors
    );
    assert_eq!(cases(&p).len(), 2);
}

/// At the top of an arm: a literal, one below zero, and a type with what it
/// carries [C18].
#[test]
fn literals_and_a_type_with_components_are_patterns() {
    let p = clean(
        "component C {\n    fn f(n: int, e: Entity) -> int {\n        let a = match n {\n            -1 => 1\n            3 => 2\n            else => 3\n        }\n        return match e {\n            Entity with Effects => 1\n            foe: Entity with Enemy, Health => 2\n            else => 3\n        }\n    }\n}\n",
    );
    let kinds: Vec<String> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::Pattern::cast)
        .map(|pat| match pat.kind() {
            ast::PatternKind::Literal { neg, token } => format!("literal {neg} {}", token.text),
            ast::PatternKind::Type(t) => format!(
                "type {} with {}",
                t.name().map(|n| n.text.clone()).unwrap_or_default(),
                t.with()
                    .iter()
                    .map(|w| w.text.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            ast::PatternKind::Typed(n, t) => format!(
                "typed {} with {}",
                n.text,
                t.map(|t| t.with().len()).unwrap_or(0)
            ),
            ast::PatternKind::Word(w) => format!("word {}", w.text),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "literal true 1",
            "literal false 3",
            "word else",
            "type Entity with Effects",
            "typed foe with 2",
            "word else"
        ]
    );
}

#[test]
fn a_keyword_cannot_name_a_case_value() {
    let src = "component C {\n    fn f(s: Step) -> int {\n        return match s {\n            .end(return) => 2\n            else => 1\n        }\n    }\n}\n";
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(
        p.errors
            .iter()
            .any(|e| e.message.contains("`return` is a keyword")),
        "{:?}",
        p.errors
    );
}

#[test]
fn a_type_alone_is_still_a_pattern() {
    let p = clean(
        "component C {\n    fn f(target: Entity) -> time {\n        return match target {\n            Player => 2s\n            who: Player => 3s\n            else   => 5s\n        }\n    }\n}\n",
    );
    let kinds: Vec<&str> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::Pattern::cast)
        .map(|pat| match pat.kind() {
            ast::PatternKind::Word(_) => "word",
            ast::PatternKind::Typed(..) => "typed",
            ast::PatternKind::Case(_) => "case",
            ast::PatternKind::Name(_) => "name",
            ast::PatternKind::Type(_) => "type",
            ast::PatternKind::Literal { .. } => "literal",
            ast::PatternKind::Missing => "missing",
        })
        .collect();
    assert_eq!(kinds, ["word", "typed", "word"]);
}

#[test]
fn an_enum_may_be_pub() {
    let p = clean(
        "pub enum Reason { melted, broken(by: Entity) }
enum Quiet { a, b }
",
    );
    let pubs: Vec<(String, bool)> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::EnumItem::cast)
        .map(|e| (e.name().unwrap().text.clone(), e.is_pub()))
        .collect();
    assert_eq!(
        pubs,
        [("Reason".to_string(), true), ("Quiet".to_string(), false)]
    );
}
