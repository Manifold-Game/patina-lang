//! An interface's marks (`@waits`, `@key(belts:conveyor)`): syntax that stands before
//! an item or a member, read into its node, beside `deprecated("…")`.

use patina_syntax::format::format;
use patina_syntax::{Parse, SyntaxKind, SyntaxNode, ast, parse_file};

fn clean(src: &str) -> Parse {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(p.errors.is_empty(), "{src}\n{:?}", p.errors);
    p
}

fn marks_of(node: &SyntaxNode) -> Vec<(String, Vec<String>)> {
    ast::marks(node)
        .map(|m| (m.word().to_string(), m.args()))
        .collect()
}

fn fns(p: &Parse) -> Vec<&SyntaxNode> {
    p.tree
        .descendants()
        .into_iter()
        .filter(|n| n.kind == SyntaxKind::FnMember)
        .collect()
}

#[test]
fn marks_stand_before_a_member_on_its_line_or_the_lines_before() {
    let p = clean(
        "pub component Wallet {\n    @computes_only @predicted pub fn balance() -> int\n    @waits\n    @reads(count, Entity.position) @changes()\n    deprecated(\"use pay\") pub fn spend(n: int)\n}\n",
    );
    let fs = fns(&p);
    assert_eq!(fs.len(), 2);
    assert_eq!(
        marks_of(fs[0]),
        [
            ("computes_only".to_string(), vec![]),
            ("predicted".to_string(), vec![])
        ]
    );
    assert_eq!(
        marks_of(fs[1]),
        [
            ("waits".to_string(), vec![]),
            (
                "reads".to_string(),
                vec!["count".to_string(), "Entity.position".to_string()]
            ),
            ("changes".to_string(), vec![]),
        ]
    );
    // The marks are nodes of their own, so the member's words read past them.
    let f = ast::FnMember::cast(fs[1]).unwrap();
    assert!(f.is_pub());
    assert_eq!(f.name().unwrap().text, "spend");
    assert_eq!(ast::deprecation(fs[1]).as_deref(), Some("use pay"));
}

#[test]
fn a_mark_stands_before_an_item_and_names_a_key() {
    let p = clean("@key(belts:conveyor) pub block Conveyor: Freezable {\n}\n");
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    let item = sf.kind_items().next().unwrap();
    assert_eq!(item.word().unwrap().text, "block");
    assert_eq!(item.name().unwrap().text, "Conveyor");
    assert!(item.is_pub());
    assert_eq!(
        marks_of(item.syntax()),
        [("key".to_string(), vec!["belts:conveyor".to_string()])]
    );
}

#[test]
fn an_asset_key_is_still_an_asset_and_a_bare_at_an_error() {
    let toks = patina_syntax::lex::lex("@base:stone @waits @ @3");
    let kinds: Vec<SyntaxKind> = toks
        .iter()
        .filter(|t| t.kind != SyntaxKind::Whitespace)
        .map(|t| t.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            SyntaxKind::Asset,
            SyntaxKind::MarkWord,
            SyntaxKind::ErrorToken,
            SyntaxKind::ErrorToken,
            SyntaxKind::Int
        ]
    );
}

#[test]
fn a_mark_left_open_is_an_error_and_the_tree_keeps_its_text() {
    let src = "component C {\n    @reads(count pub fn f()\n}\n";
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(
        p.errors
            .iter()
            .any(|e| e.message.contains("close the mark")),
        "{:?}",
        p.errors
    );
}

#[test]
fn the_formatter_writes_a_mark_as_it_reads() {
    let src = "pub component Wallet {\n    @reads( count ,Entity.position ) @key( a:b )   pub fn f()\n}\n";
    let out = format(src).expect("formats");
    assert_eq!(
        out,
        "pub component Wallet {\n    @reads(count, Entity.position) @key(a:b) pub fn f()\n}\n"
    );
}

#[test]
fn an_extends_functions_take_marks_and_stay_public() {
    let p = clean(
        "extend Motions {\n    @predicted_on_its_first pub fn pull(toward: Vec3)\n    pub fn stop()\n}\n",
    );
    let fs = fns(&p);
    assert_eq!(fs.len(), 2);
    assert_eq!(
        marks_of(fs[0]),
        [("predicted_on_its_first".to_string(), vec![])]
    );
    assert!(fs.iter().all(|f| ast::has_pub(f)));
}
