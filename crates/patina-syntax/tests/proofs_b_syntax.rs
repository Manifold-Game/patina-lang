//! Proofs of decided rules read by the parser (decision-proofs, unit r4/proofs-b):
//! `try x ?? y` is `(try x) ?? y`; there is no `loop` and no `repeat`; `pub` and
//! `internal` on a function or a constant at the top of a file are read (the checker
//! refuses them, P0419).

use patina_syntax::{Parse, SyntaxKind as K, parse_file};

fn clean(src: &str) -> Parse {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(p.errors.is_empty(), "{src}\n{:?}", p.errors);
    p
}

/// `try x ?? y` is read as `(try x) ?? y`, as `wait x ?? y` is: the `??` handles
/// what the `try` gives. `try (x ?? y)` writes the other meaning.
#[test]
fn try_then_or_else_is_read_as_the_try_first() {
    let p = clean(
        "component W {
    fn f() -> int fails Oops {
        let a = try g() ?? 1
        let b = try (g() ?? 1)
        return a + b
    }
}
",
    );
    let all = p.tree.descendants();
    let or_else: Vec<_> = all
        .iter()
        .filter(|n| n.kind == K::BinaryExpr && n.tokens().any(|t| t.text == "??"))
        .collect();
    assert_eq!(or_else.len(), 2);
    let left_is_try: Vec<bool> = or_else
        .iter()
        .map(|n| n.nodes().next().is_some_and(|l| l.kind == K::TryExpr))
        .collect();
    assert_eq!(
        left_is_try,
        [true, false],
        "`try g() ?? 1` is `(try g()) ?? 1`"
    );
}

/// There is no `loop` and no `repeat` [M8]: neither is a statement. `loop { }` has
/// the shape of a block in one of the host's contexts (`server { }`), so the parser
/// reads it as one and the checker refuses the word (no host lists it); `repeat 3 {`
/// has no shape at all.
#[test]
fn loop_and_repeat_are_no_statements() {
    let src = "component W {\n    var n = 0\n    fn f() {\n        loop {\n            n += 1\n        }\n    }\n}\n";
    let p = parse_file(src);
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    assert!(
        p.tree
            .descendants()
            .iter()
            .any(|n| n.kind == patina_syntax::SyntaxKind::ContextBlock)
    );
    let src = "component W {\n    var n = 0\n    fn f() {\n        repeat 3 {\n            n += 1\n        }\n    }\n}\n";
    assert!(
        !parse_file(src).errors.is_empty(),
        "`repeat 3 {{` is refused"
    );
}

/// `pub` and `internal` on a top-level function or constant are read, so the
/// checker can say why they are refused (P0419), not "expected an item".
#[test]
fn pub_and_internal_on_a_top_level_item_are_read() {
    let p = clean(
        "internal fn grow(n: int) -> int => n + 1
internal let size = 2
pub let most = 3
",
    );
    let lets = p
        .tree
        .descendants()
        .iter()
        .filter(|n| n.kind == K::SettingMember)
        .count();
    assert_eq!(lets, 2);
}
