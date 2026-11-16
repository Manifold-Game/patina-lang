//! Rung 13 (the questbook): what the tree parser reads that it did not.
//!
//! - `pattern where cond => …`: a match arm taken only when the condition holds.
//! - `pub data Chapter in "quests/"`: a kind of data file [Q2].
//! - `ref Quest`: the id of a `Quest` record in the same data [Q6].

use patina_syntax::{SyntaxKind as K, ast, parse_file};

fn clean(src: &str) -> patina_syntax::Parse {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(p.errors.is_empty(), "{src}\n{:?}", p.errors);
    p
}

#[test]
fn an_arm_may_have_a_where() {
    let src = "struct Collect {
    item: Item
    fn counts(what: Happened) -> int => match what {
        .picked_up(kind, amount) where kind == item => amount
        .reported(key, amount: _) where key == \"x\" && item == item => { 1 }
        else => 0
    }
}
";
    let p = clean(src);
    let arms: Vec<_> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::MatchArm::cast)
        .collect();
    assert_eq!(arms.len(), 3);
    let guards: Vec<Option<String>> = arms
        .iter()
        .map(|a| a.guard().map(|g| g.0.text().trim().to_string()))
        .collect();
    assert_eq!(
        guards,
        [
            Some("kind == item".to_string()),
            Some("key == \"x\" && item == item".to_string()),
            None
        ]
    );
    // The body is still the arm's value, not the guard.
    let bodies: Vec<String> = arms
        .iter()
        .map(|a| match a.body() {
            Some(ast::ArmBody::Expr(e)) => e.0.text().trim().to_string(),
            Some(ast::ArmBody::Block(b)) => b.0.text().trim().to_string(),
            _ => String::new(),
        })
        .collect();
    assert_eq!(bodies, ["amount", "{ 1 }", "0"]);
}

#[test]
fn tasks_pta_parses() {
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/scripts/11-questbook/tasks.pta"
    ))
    .unwrap();
    clean(&src);
}

#[test]
fn a_data_kind_is_declared() {
    let src = "pub data Chapter in \"quests/\"\ndata Note in \"notes/\"\n\npub struct Chapter {\n    title: string\n}\n";
    let p = clean(src);
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    let kinds: Vec<(bool, String, String)> = sf
        .data_kinds()
        .map(|d| {
            (
                d.is_pub(),
                d.name().unwrap().text.clone(),
                d.folder().unwrap().text.clone(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            (true, "Chapter".into(), "\"quests/\"".into()),
            (false, "Note".into(), "\"notes/\"".into())
        ]
    );
    assert_eq!(sf.structs().count(), 1);
}

#[test]
fn a_data_kind_names_its_folder() {
    let p = parse_file("pub data Chapter in quests\n");
    let words: Vec<&str> = p.errors.iter().map(|e| e.message.as_str()).collect();
    assert_eq!(
        words,
        ["expected the folder the files are in, as a string, found `quests`"]
    );
}

#[test]
fn data_is_still_a_name_in_code() {
    clean(
        "component Book {\n    on use(user: Entity) {\n        for c in data.all(Chapter) { }\n    }\n}\n",
    );
}

#[test]
fn a_reference_is_a_type() {
    let p = clean(
        "pub struct Quest {\n    id: string\n    requires: [ref Quest] = []\n    after: ref Quest?\n}\n",
    );
    let refs: Vec<(bool, Option<String>)> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::TypeRef::cast)
        .map(|t| (t.is_ref(), t.name().map(|n| n.text.clone())))
        .collect();
    assert_eq!(
        refs,
        [
            (false, Some("string".into())),
            (false, None),
            (true, Some("Quest".into())),
            (true, Some("Quest".into())),
        ]
    );
    assert!(p.tree.descendants().iter().any(|n| n.kind == K::RefMark));
}
