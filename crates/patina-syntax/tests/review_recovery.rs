//! Review 2026-11-11, SY2: one mistake costs one error and one line.
//!
//! Recovery used to count brackets with a number that a stray `)` or `]` took below
//! zero, after which it never stopped: the rest of the file went into one error node,
//! so later mistakes were not reported and a language server lost every later handler.

use patina_syntax::lex::lex;
use patina_syntax::{Parse, SyntaxKind as K, parse_file};

fn count(p: &Parse, kind: K) -> usize {
    p.tree
        .descendants()
        .iter()
        .filter(|n| n.kind == kind)
        .count()
}

/// The words used as names anywhere in the tree: what survived as code.
fn names(p: &Parse) -> Vec<String> {
    p.tree
        .descendants()
        .iter()
        .filter(|n| n.kind == K::NameRef)
        .filter_map(|n| n.tokens().next().map(|t| t.text.clone()))
        .collect()
}

fn messages(p: &Parse) -> Vec<&str> {
    p.errors.iter().map(|e| e.message.as_str()).collect()
}

fn line_of(src: &str, offset: u32) -> usize {
    src[..offset as usize].matches('\n').count() + 1
}

#[test]
fn a_stray_closing_paren_costs_one_error_and_one_line() {
    let src = "component Counter {\n    sync var clicks = 0\n    on use(by: Player) {\n        clicks += 1\n        by.tell(\"Ten more!\"))\n        after()\n    }\n    on other() {\n        nope += 1\n    }\n}\ncomponent Second {\n    on use() { nope2 += 1 }\n}\n";
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert_eq!(p.errors.len(), 1, "{:?}", messages(&p));
    assert_eq!(line_of(src, p.errors[0].range.start), 5);
    assert_eq!(count(&p, K::Component), 2, "{:?}", p.tree);
    assert_eq!(count(&p, K::Handler), 3, "{:?}", p.tree);
    let names = names(&p);
    for kept in ["after", "nope", "nope2"] {
        assert!(names.iter().any(|n| n == kept), "`{kept}` was lost");
    }
}

#[test]
fn a_stray_closing_bracket_costs_one_error_and_one_line() {
    let src = "component Counter {\n    sync var clicks = 0\n    on use(by: Player) {\n        clicks = 1]\n        after()\n    }\n    on other() { nope += 1 }\n}\n";
    let p = parse_file(src);
    assert_eq!(p.errors.len(), 1, "{:?}", messages(&p));
    assert_eq!(line_of(src, p.errors[0].range.start), 4);
    assert_eq!(count(&p, K::Handler), 2, "{:?}", p.tree);
    let names = names(&p);
    assert!(names.iter().any(|n| n == "after") && names.iter().any(|n| n == "nope"));
}

#[test]
fn stray_closers_between_items_cost_one_error_a_line() {
    let src = ")\n]\ncomponent C {\n    on use() { a() }\n}\n)\n";
    let p = parse_file(src);
    assert_eq!(p.errors.len(), 3, "{:?}", messages(&p));
    assert_eq!(count(&p, K::Component), 1);
    assert_eq!(count(&p, K::Handler), 1);
}

#[test]
fn a_missing_colon_in_a_parameter_costs_one_error() {
    let src = "component Counter {\n    sync var clicks = 0\n    on use(by Player) {\n        clicks += 1\n    }\n    on player_joined(who: Player) {\n        nope += 1\n    }\n}\n";
    let p = parse_file(src);
    assert_eq!(p.errors.len(), 1, "{:?}", messages(&p));
    assert_eq!(line_of(src, p.errors[0].range.start), 3);
    assert!(p.errors[0].message.contains("`:`"), "{:?}", messages(&p));
    assert_eq!(count(&p, K::Component), 1);
    assert_eq!(count(&p, K::Handler), 2);
    // Both handlers kept their bodies, and the first its parameter and its type.
    let handlers: Vec<_> = p
        .tree
        .descendants()
        .into_iter()
        .filter(|n| n.kind == K::Handler)
        .collect();
    for h in &handlers {
        assert!(h.node(K::Block).is_some(), "{h:?}");
    }
    let param = handlers[0]
        .node(K::ParamList)
        .and_then(|l| l.node(K::Param))
        .expect("the parameter");
    assert!(param.node(K::Name).is_some() && param.node(K::TypeRef).is_some());
}

#[test]
fn junk_inside_brackets_is_skipped_up_to_their_closer() {
    // Each line has one mistake inside a bracket the parser opened; the code after the
    // closer on the same line, and the next line, are read as written.
    let src = "component C {\n    on use() {\n        f(a b).g()\n        let xs = [1 2].len()\n        let y = (a b) + c\n        after()\n    }\n    fn h(a: int b: int) { inside() }\n}\n";
    let p = parse_file(src);
    assert_eq!(p.errors.len(), 4, "{:?}", messages(&p));
    let lines: Vec<usize> = p
        .errors
        .iter()
        .map(|e| line_of(src, e.range.start))
        .collect();
    assert_eq!(lines, [3, 4, 5, 8]);
    let names = names(&p);
    for kept in ["g", "len", "c", "after", "inside"] {
        assert!(
            names.iter().any(|n| n == kept),
            "`{kept}` was lost: {:?}",
            p.tree
        );
    }
}

#[test]
fn a_bracket_never_closed_costs_its_block_not_the_file() {
    let src = "component C {\n    on use() {\n        by.tell((\"x\")\n        clicks += 1\n    }\n    on other() {\n        nope += 1\n    }\n}\ncomponent Second {\n}\n";
    let p = parse_file(src);
    assert_eq!(p.errors.len(), 1, "{:?}", messages(&p));
    assert_eq!(count(&p, K::Component), 2, "{:?}", p.tree);
    assert_eq!(count(&p, K::Handler), 2, "{:?}", p.tree);
    assert!(names(&p).iter().any(|n| n == "nope"));
}

#[test]
fn a_stray_closer_in_a_block_inside_a_call_keeps_the_lines_after_it() {
    // The lexer keeps its own bracket stack to class line breaks. A stray `)` used to
    // pop the block's `{`, leaving the call's `(` on top, so every later line break in
    // the block was trivia and the lines ran together.
    let src = "component C {\n    on use() {\n        let x = pick(if a {\n            first())\n            second()\n            2\n        } else { 3 })\n        after()\n    }\n}\n";
    let breaks: Vec<K> = lex(src)
        .into_iter()
        .filter(|t| matches!(t.kind, K::Newline | K::LineBreak))
        .map(|t| t.kind)
        .collect();
    // Only the break after `pick(if a {`'s line... every line here ends a statement
    // or follows `{`: none is inside the call's brackets alone.
    assert_eq!(
        breaks.iter().filter(|k| **k == K::LineBreak).count(),
        0,
        "{breaks:?}"
    );
    let p = parse_file(src);
    assert_eq!(p.errors.len(), 1, "{:?}", messages(&p));
    assert_eq!(line_of(src, p.errors[0].range.start), 4);
    let names = names(&p);
    for kept in ["first", "second", "after"] {
        assert!(
            names.iter().any(|n| n == kept),
            "`{kept}` was lost: {:?}",
            p.tree
        );
    }
}

#[test]
fn one_mistake_is_not_reported_twice_at_one_token() {
    for (src, line) in [
        // A value the lexer cannot read: once "expected an expression", once "expected
        // the end of the line", both at `1e9`.
        (
            "component C {\n    on use() {\n        clicks = 1e9\n    }\n}\n",
            3,
        ),
        // A member that cannot start: the handler header and its recovery.
        (
            "component C {\n    on use() nope\n    on other() { a() }\n}\n",
            2,
        ),
        (
            "component C {\n    on use() {\n        f(let)\n        after()\n    }\n}\n",
            3,
        ),
    ] {
        let p = parse_file(src);
        assert_eq!(p.errors.len(), 1, "{src}\n{:?}", messages(&p));
        assert_eq!(line_of(src, p.errors[0].range.start), line);
    }
}

#[test]
fn recovery_still_stops_where_it_did() {
    // The cases the old loop handled: a broken line ends at its line end, at the
    // block's `}`, or before a word that starts the next member.
    let src = "component C {\n sync var x = \n on use() {\n  x += \n  let y = 2\n }\n wat\n fn f() { 1 + }\n fn g() { ok() }\n}\n";
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert_eq!(p.errors.len(), 4, "{:?}", messages(&p));
    assert_eq!(count(&p, K::Handler), 1);
    assert_eq!(count(&p, K::LetStmt), 1);
    assert_eq!(count(&p, K::FnMember), 2);
    assert!(names(&p).iter().any(|n| n == "ok"));
}
