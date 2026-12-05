//! Round 3, names: what the tree parser reads for the owner's decisions of 2026-12-04.
//!
//! - A `,` or the end of the line parts a struct's fields, as it parts enum cases [A4].

use patina_syntax::{Mode, Parse, ast, parse, parse_file};

fn clean(src: &str) -> Parse {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(p.errors.is_empty(), "{src}\n{:?}", p.errors);
    if let Err(e) = parse(src, Mode::File) {
        panic!("the recogniser: {}:{}: {}\n{src}", e.line, e.col, e.message);
    }
    p
}

fn fields(p: &Parse) -> Vec<Vec<(String, Option<String>)>> {
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    sf.structs()
        .map(|s| {
            s.fields()
                .map(|f| {
                    (
                        f.name().unwrap().text.clone(),
                        f.default().map(|e| e.0.text().trim().to_string()),
                    )
                })
                .collect()
        })
        .collect()
}

#[test]
fn struct_fields_on_one_line_are_parted_by_commas() {
    let p = clean(
        "struct Pos { x: int, y: int }\n\
         pub struct Collect: QuestTask {\n    item: Item, count: int = 1\n\n    fn goal() -> int => count\n}\n\
         struct Trailing {\n    a: int,\n    b: int,\n}\n",
    );
    let got = fields(&p);
    let names: Vec<Vec<&str>> = got
        .iter()
        .map(|s| s.iter().map(|(n, _)| n.as_str()).collect())
        .collect();
    assert_eq!(
        names,
        vec![vec!["x", "y"], vec!["item", "count"], vec!["a", "b"]]
    );
    assert_eq!(got[1][1].1.as_deref(), Some("1"));
}

#[test]
fn two_fields_with_nothing_between_them_are_an_error() {
    let p = parse_file("struct Pos { x: int y: int }\n");
    assert_eq!(p.errors.len(), 1, "{:?}", p.errors);
    assert!(
        p.errors[0].message.contains("expected the end of the line"),
        "{:?}",
        p.errors
    );
}
