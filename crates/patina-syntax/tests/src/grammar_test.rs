use super::*;

const COUNTER: &str = "// A counter.\ncomponent Counter {\n    sync var clicks = 0\n\n    on use(by: Player) {\n        clicks += 1\n        let lap = clicks % 10 == 0\n        if lap {\n            by.tell(\"Ten more!\")\n        } else { return }\n    }\n}\n";

#[test]
fn the_counter_parses_losslessly() {
    let p = parse_file(COUNTER);
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    assert_eq!(p.tree.text(), COUNTER);
    let handler = p
        .tree
        .descendants()
        .into_iter()
        .find(|n| n.kind == K::Handler)
        .expect("a handler");
    assert!(handler.node(K::ParamList).is_some());
    let kinds: Vec<K> = p.tree.descendants().iter().map(|n| n.kind).collect();
    for k in [
        K::AssignStmt,
        K::LetStmt,
        K::IfStmt,
        K::CallExpr,
        K::BinaryExpr,
    ] {
        assert!(kinds.contains(&k), "{k:?} missing:\n{:?}", p.tree);
    }
}

#[test]
fn precedence() {
    let p = parse_file("component C {\n on use() {\n  let x = 1 + 2 * 3 == 7 && true\n }\n}\n");
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    let let_stmt = p
        .tree
        .descendants()
        .into_iter()
        .find(|n| n.kind == K::LetStmt)
        .unwrap();
    let top = let_stmt.node(K::BinaryExpr).unwrap();
    assert_eq!(top.token_text("&&").map(|t| t.text.as_str()), Some("&&"));
}

#[test]
fn errors_recover_and_keep_every_byte() {
    let src = "component C {\n sync var x = \n on use() {\n  x += \n  let y = 2\n }\n wat\n}\n";
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(!p.errors.is_empty());
    // the handler and its `let` survived the broken line before them.
    let kinds: Vec<K> = p.tree.descendants().iter().map(|n| n.kind).collect();
    assert!(
        kinds.contains(&K::Handler) && kinds.contains(&K::LetStmt),
        "{:?}",
        p.tree
    );
}

#[test]
fn labelled_arguments() {
    let p = parse_file("component C {\n on use() { f(a, from: \"x\") }\n}\n");
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    let labels = p
        .tree
        .descendants()
        .into_iter()
        .filter(|n| n.kind == K::Label)
        .count();
    assert_eq!(labels, 1);
}
