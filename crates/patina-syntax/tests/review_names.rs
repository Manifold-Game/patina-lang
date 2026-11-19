//! Review 2026-11-11, the parser's half of SY12: invalid code it took.
//!
//! `name()` took any word wherever a name is declared, so `let return = 5` and
//! `fn on(…)` built, declaring names that can never be read back. And `sync()` with
//! nothing in its brackets was read as plain `sync`.
//!
//! The capitalisation rule [C8] for the same names is the checker's (pt-sema).

use patina_syntax::{Parse, SyntaxKind as K, parse_file};

fn body(stmts: &str) -> String {
    format!(
        "component C {{
    on use(by: Player) {{
{stmts}
    }}
}}
"
    )
}

fn clean(src: &str) -> Parse {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(
        p.errors.is_empty(),
        "{src}
{:?}",
        p.errors
    );
    p
}

fn count(p: &Parse, kind: K) -> usize {
    p.tree
        .descendants()
        .iter()
        .filter(|n| n.kind == kind)
        .count()
}

/// The kinds of the statements in the first handler's body.
fn statements(p: &Parse) -> Vec<K> {
    let nodes = p.tree.descendants();
    let handler = nodes
        .iter()
        .find(|n| n.kind == K::Handler)
        .expect("a handler");
    handler
        .node(K::Block)
        .expect("a body")
        .nodes()
        .map(|n| n.kind)
        .collect()
}

fn one_error_at(src: &str, at: &str, says: &str) -> Parse {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert_eq!(p.errors.len(), 1, "{src}\n{:?}", p.errors);
    let e = &p.errors[0];
    assert_eq!(
        &src[e.range.start as usize..e.range.end as usize],
        at,
        "{src}"
    );
    assert!(e.message.contains(says), "{src}\n{e:?}");
    p
}

#[test]
fn sy12_a_keyword_cannot_be_a_name_that_is_read_bare() {
    // Locals: the reviewer's cases, and each way a local is made.
    for (stmt, word) in [
        ("let return = 5", "return"),
        ("let in = 6", "in"),
        ("var if = 1", "if"),
        ("let true = 1", "true"),
        ("for while in things { }", "while"),
        ("if let else = find() { }", "else"),
        ("let n = match v { fail: Player => 1, else => 0 }", "fail"),
    ] {
        let p = one_error_at(
            &body(&format!("        {stmt}\n        after()")),
            word,
            "keyword",
        );
        // The statement is still read whole: the mistake costs nothing after it.
        assert_eq!(statements(&p).len(), 2, "{stmt}: {:?}", p.tree);
    }
    // Members and items.
    for (src, word) in [
        (
            "component C {\n    fn on(n: int) { }\n    fn ok() { }\n}\n",
            "on",
        ),
        (
            "component C {\n    sync var for = 0\n    fn ok() { }\n}\n",
            "for",
        ),
        (
            "component C {\n    let let = 0\n    fn ok() { }\n}\n",
            "let",
        ),
        (
            "component C {\n    needs match: Thing\n    fn ok() { }\n}\n",
            "match",
        ),
        (
            "component C {\n    event wait\n    fn ok() { }\n}\n",
            "wait",
        ),
        (
            "component C {\n    upgrade(var) { }\n    fn ok() { }\n}\n",
            "var",
        ),
        ("component fn {\n    fn ok() { }\n}\n", "fn"),
        ("struct return {\n    fn ok() { }\n}\n", "return"),
        ("enum if { a }\ncomponent C {\n    fn ok() { }\n}\n", "if"),
        ("trait defer {\n    fn ok()\n}\n", "defer"),
        ("amount emit\ncomponent C {\n    fn ok() { }\n}\n", "emit"),
    ] {
        let p = one_error_at(src, word, "keyword");
        assert_eq!(
            count(&p, K::FnMember),
            if word == "on" { 2 } else { 1 },
            "{src}"
        );
    }
}

#[test]
fn sy12_labels_fields_and_cases_may_be_any_word() {
    // A parameter's name is its label [C12: any word can be a label]; a field is the
    // label of its struct's literal; a case is only ever written after a `.`.
    let p = clean(
        "host fn Entity.start_cooldown(key: string, for: time) = \"Reaction.start_cooldown_of\"\nenum Power { on, off, in, return, if(for: time) }\nstruct Slow {\n    for: time\n    in: Region\n}\ncomponent Effects {\n    pub fn apply(effect: Effect, for: time, in: Region, if: bool) {\n        applied += 1\n    }\n    on use(by: Player) {\n        by.Effects.apply(slow, for: 5s, in: here, if: true)\n        power = .on\n        let s = Slow(for: 2s, in: here)\n    }\n}\n",
    );
    assert_eq!(count(&p, K::EnumCase), 5);
    assert_eq!(count(&p, K::FieldMember), 2);
    assert_eq!(count(&p, K::Param), 8);
}

#[test]
fn sy12_sync_with_empty_brackets_is_an_error() {
    let src = "component C {\n    sync() var clicks = 0\n    fn ok() { }\n}\n";
    let p = one_error_at(src, ")", "sync(");
    assert_eq!(count(&p, K::VarMember), 1);
    assert_eq!(count(&p, K::FnMember), 1);
    clean(
        "component C {\n    sync var a = 0\n    sync(owner) var b = 0\n    sync(viewers) var c = 0\n    sync(Party) var d = 0\n}\n",
    );
}

/// D62: a parameter whose label is a keyword gives its body a name of its own
/// (`for length: time`); the parser said "expected `:` … found `length`".
#[test]
fn a_keyword_label_takes_a_name_for_the_body() {
    let p = clean(
        "component Effects {\n    pub fn hold(effect: Effect, for length: time) {\n        applied += 1\n    }\n}\n",
    );
    let params: Vec<(String, Option<String>)> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(patina_syntax::ast::Param::cast)
        .map(|q| {
            (
                q.name().map(|t| t.text.clone()).unwrap_or_default(),
                q.inner().map(|t| t.text.clone()),
            )
        })
        .collect();
    assert_eq!(
        params,
        [
            ("effect".to_string(), None),
            ("for".to_string(), Some("length".to_string()))
        ]
    );
}
