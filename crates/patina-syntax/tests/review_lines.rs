//! Review 2026-11-11: where lines end and what a file may start with.
//!
//! SY3: a line ending in a name called `step`, `until`, `down_to` or `div` swallowed
//! the next line, because the lexer took those words for operators wherever they stood.
//! Only the parser knows whether a word is an operator, so it decides.

use patina_syntax::lex::lex;
use patina_syntax::{Parse, SyntaxKind as K, parse_file};

fn body(stmts: &str) -> String {
    format!("component C {{\n    on use(by: Player) {{\n{stmts}\n    }}\n}}\n")
}

fn parse_body(stmts: &str) -> Parse {
    let src = body(stmts);
    let p = parse_file(&src);
    assert_eq!(p.tree.text(), src);
    p
}

/// The kinds of the statements in the handler's body.
fn statements(p: &Parse) -> Vec<K> {
    let nodes = p.tree.descendants();
    let handler = nodes
        .iter()
        .find(|n| n.kind == K::Handler)
        .expect("a handler");
    let block = handler.node(K::Block).expect("a body");
    block.nodes().map(|n| n.kind).collect()
}

fn clean(p: &Parse) {
    assert!(p.errors.is_empty(), "{:?}\n{:?}", p.errors, p.tree);
}

#[test]
fn sy3_a_name_called_like_a_word_operator_ends_its_line() {
    for word in ["step", "until", "down_to", "div"] {
        let p = parse_body(&format!(
            "        let {word} = 2\n        clicks += {word}\n        by.tell(\"x\")"
        ));
        clean(&p);
        assert_eq!(
            statements(&p),
            [K::LetStmt, K::AssignStmt, K::ExprStmt],
            "{word}"
        );

        let p = parse_body(&format!("        clicks = {word}\n        clicks += 1"));
        clean(&p);
        assert_eq!(statements(&p), [K::AssignStmt, K::AssignStmt], "{word}");

        // It used to become the call `step(clicks)`.
        let p = parse_body(&format!("        clicks = {word}\n        (clicks)"));
        clean(&p);
        assert_eq!(statements(&p), [K::AssignStmt, K::ExprStmt], "{word}");
        assert!(
            !p.tree.descendants().iter().any(|n| n.kind == K::CallExpr),
            "{word}: {:?}",
            p.tree
        );

        // As a call's last argument, a return value, a list's last item.
        let p = parse_body(&format!(
            "        f(a, {word})\n        let xs = [1, {word}]\n        return {word}"
        ));
        clean(&p);
        assert_eq!(statements(&p), [K::ExprStmt, K::LetStmt, K::ReturnStmt]);
    }
}

#[test]
fn sy3_the_lexer_no_longer_guesses_about_words() {
    for word in ["step", "until", "down_to", "div"] {
        let breaks: Vec<K> = lex(&format!("a = {word}\nb = 1\n"))
            .into_iter()
            .filter(|t| matches!(t.kind, K::Newline | K::LineBreak))
            .map(|t| t.kind)
            .collect();
        assert_eq!(breaks, [K::Newline, K::Newline], "{word}");
    }
}

#[test]
fn sy3_a_line_still_continues_after_div_used_as_an_operator() {
    // grammar.md: a line continues when it ends with an operator.
    for between in [
        "\n",
        "\n\n",
        " // halves\n",
        "\n            // a comment line\n\n",
    ] {
        let p = parse_body(&format!(
            "        let half = total div{between}            2\n        after()"
        ));
        clean(&p);
        assert_eq!(statements(&p), [K::LetStmt, K::ExprStmt], "{between:?}");
        let nodes = p.tree.descendants();
        let binary = nodes
            .iter()
            .find(|n| n.kind == K::BinaryExpr)
            .expect("a div");
        assert_eq!(binary.nodes().count(), 2, "both sides: {binary:?}");
        // The break after the operator is trivia in the tree, like after `+`.
        let after_div: Vec<K> = binary
            .children
            .iter()
            .map(|c| c.kind())
            .filter(|k| matches!(k, K::Newline | K::LineBreak))
            .collect();
        assert!(!after_div.contains(&K::Newline), "{after_div:?}");
    }
    // A name `div` used as a value, then the operator, across a line.
    let p = parse_body(
        "        let div = 3\n        let q = div div\n            div\n        after()",
    );
    clean(&p);
    assert_eq!(statements(&p), [K::LetStmt, K::LetStmt, K::ExprStmt]);
}

#[test]
fn sy3_rung_sevens_own_names_parse() {
    // tests/mods/patina-grapple/scripts/pull.pta names a function `step` and a
    // parameter `until`.
    let src = "struct Pull: Motion {\n    toward: Vec3\n    fn step(body: Body) -> Step {\n        let until = toward\n        let reached = until\n        return reached\n    }\n}\n";
    let p = parse_file(src);
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    let lets = p
        .tree
        .descendants()
        .iter()
        .filter(|n| n.kind == K::LetStmt)
        .count();
    assert_eq!(lets, 2);
}
