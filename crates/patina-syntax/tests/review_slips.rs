//! Review 2026-11-11, SY11: three small slips that refused valid code.
//!
//! - `?.` starting a line did not continue the line above, though `.` did;
//! - a variable named `start` before a word operator was read as `start f()`;
//! - an asset's path took any `/`, so a `//` comment right after it was swallowed.

use patina_syntax::lex::lex;
use patina_syntax::{Parse, SyntaxKind as K, parse_file};

fn body(stmts: &str) -> String {
    format!("component C {{\n    on use(by: Player) {{\n{stmts}\n    }}\n}}\n")
}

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

#[test]
fn sy11_an_optional_chain_may_start_a_line() {
    for between in [
        "\n",
        "\n\n",
        " // the task\n",
        "\n            // may be gone\n",
    ] {
        let p = clean(&body(&format!(
            "        t{between}            ?.cancel()\n        after()"
        )));
        assert_eq!(statements(&p), [K::ExprStmt, K::ExprStmt], "{between:?}");
        assert_eq!(count(&p, K::OptFieldExpr), 1);
    }
    // Mixed with `.`, as a chain is written.
    let p = clean(&body(
        "        let n = world.find(key)\n            ?.owner\n            .name\n            ?.len()\n        after()",
    ));
    assert_eq!(statements(&p), [K::LetStmt, K::ExprStmt]);
    assert_eq!(count(&p, K::OptFieldExpr), 2);
}

#[test]
fn sy11_start_is_a_name_before_a_word_operator() {
    let p = clean(&body(
        "        let start = 6\n        clicks = start div 2\n        clicks = start",
    ));
    assert_eq!(count(&p, K::StartExpr), 0);
    assert_eq!(count(&p, K::BinaryExpr), 1);
    let p = clean(&body(
        "        let start = 6\n        clicks = start + start * start",
    ));
    assert_eq!(count(&p, K::StartExpr), 0);
    // And it still starts a task before a call.
    let p = clean(&body(
        "        start tick()\n        let t = start self.run(1)\n        start div(2)",
    ));
    assert_eq!(count(&p, K::StartExpr), 2, "{:?}", p.tree);
}

#[test]
fn sy11_a_comment_right_after_an_asset_is_a_comment() {
    let kinds = |src: &str| -> Vec<(K, String)> {
        lex(src)
            .into_iter()
            .filter(|t| t.kind != K::Whitespace)
            .map(|t| (t.kind, t.text))
            .collect()
    };
    assert_eq!(
        kinds("@base:brass_key// the key"),
        [
            (K::Asset, "@base:brass_key".to_string()),
            (K::Comment, "// the key".to_string())
        ]
    );
    assert_eq!(
        kinds("@base:sounds/creak.loud//x"),
        [
            (K::Asset, "@base:sounds/creak.loud".to_string()),
            (K::Comment, "//x".to_string())
        ]
    );
    // Paths are unchanged; a `/` with no name after it is not part of one.
    for whole in [
        "@base:a/b/c",
        "@patina-grapple:grapple",
        "@game:ui/hud.main",
        "@base:a-b/c_d",
    ] {
        assert_eq!(kinds(whole), [(K::Asset, whole.to_string())]);
    }
    assert_eq!(
        kinds("@base:a/ 2"),
        [
            (K::Asset, "@base:a".to_string()),
            (K::Punct, "/".to_string()),
            (K::Int, "2".to_string())
        ]
    );
    let p = clean(
        "component C {\n    let key = @base:brass_key// the key\n    let creak = @base:sounds/creak\n}\n",
    );
    assert_eq!(count(&p, K::SettingMember), 2);
}
