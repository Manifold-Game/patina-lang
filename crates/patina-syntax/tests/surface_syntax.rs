//! What one mod shows another, as the tree parser reads it: `import mod.Name` and
//! `import mod.Name as Other` [D6, X1], `pub let` [X4] and `pub block` [X5].

use patina_syntax::{Mode, Parse, ast, parse, parse_file};

fn clean(src: &str) -> Parse {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(p.errors.is_empty(), "{src}\n{:?}", p.errors);
    // The old recogniser reads it too.
    if let Err(e) = parse(src, Mode::File) {
        panic!("the recogniser: {}:{}: {}\n{src}", e.line, e.col, e.message);
    }
    p
}

#[test]
fn an_import_names_a_mod_and_one_of_its_names() {
    let p = clean(
        "import helpers.Shake\nimport beltworks.Conveyor as Belt\n\ncomponent Tremor {\n    needs shake: Shake\n}\n",
    );
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    let got: Vec<_> = sf
        .imports()
        .map(|i| {
            (
                i.module().unwrap().text.as_str(),
                i.name().unwrap().text.as_str(),
                i.alias().map(|a| a.text.as_str()),
                i.called().unwrap().text.as_str(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("helpers", "Shake", None, "Shake"),
            ("beltworks", "Conveyor", Some("Belt"), "Belt"),
        ]
    );
    assert_eq!(sf.components().count(), 1);
}

#[test]
fn an_import_without_its_name_is_one_error() {
    let p = parse_file("import helpers\ncomponent C {\n}\n");
    assert_eq!(p.errors.len(), 1, "{:?}", p.errors);
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    assert_eq!(sf.components().count(), 1);
}

#[test]
fn a_setting_may_be_pub() {
    let p = clean("pub component Conveyor {\n    pub let speed = 2m/s\n    let spacing = 1\n}\n");
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    let c = sf.components().next().unwrap();
    let settings: Vec<(String, bool)> = c
        .members()
        .filter_map(|m| match m {
            ast::Member::Setting(s) => Some((s.name().unwrap().text.clone(), s.is_pub())),
            _ => None,
        })
        .collect();
    assert_eq!(
        settings,
        [("speed".to_string(), true), ("spacing".to_string(), false)]
    );
}

#[test]
fn a_block_may_be_pub() {
    let p = clean("pub block Conveyor: Freezable {\n}\nblock Bloom {\n}\n");
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    let got: Vec<(String, bool)> = sf
        .blocks()
        .map(|b| (b.name().unwrap().text.clone(), b.is_pub()))
        .collect();
    assert_eq!(
        got,
        [("Conveyor".to_string(), true), ("Bloom".to_string(), false)]
    );
}
