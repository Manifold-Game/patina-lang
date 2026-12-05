use super::{Before, InBlock, Open, before, in_block_string};

fn read(s: &str) -> Option<Before> {
    let at = s.find('|').unwrap();
    before(&s.replace('|', ""), at)
}

fn record(name: Option<&str>, written: &[&str], label: Option<&str>) -> Open {
    Open::Record {
        name: name.map(str::to_string),
        written: written.iter().map(|w| w.to_string()).collect(),
        label: label.map(str::to_string),
    }
}

#[test]
fn what_is_open_before_the_cursor() {
    // A field's name in the root record, after one written.
    let b = read("Chapter(\n    id: \"game:x\",\n    ti|").unwrap();
    assert_eq!(b.open, [record(Some("Chapter"), &["id"], None)]);
    assert_eq!(b.in_string, None);
    // A value in a list in a nameless record in a list.
    let b = read("Chapter(quests: [(id: \"a\", tasks: [(kind: |").unwrap();
    assert_eq!(
        b.open,
        [
            record(Some("Chapter"), &["quests"], Some("quests")),
            Open::List,
            record(None, &["id", "tasks"], Some("tasks")),
            Open::List,
            record(None, &["kind"], Some("kind")),
        ]
    );
    // Inside a string, with `(` and `"` escaped in it.
    let b = read("Chapter(icon: \"a(\\\"|").unwrap();
    assert_eq!(b.in_string, Some(15));
    // Closed brackets are gone; a comment says nothing, and is no place for it.
    let b = read("A(x: B(y: 1), // c(\n z: [1, 2], |").unwrap();
    assert_eq!(b.open, [record(Some("A"), &["x", "z"], None)]);
    assert_eq!(read("A( // what |"), None);
    assert_eq!(read("A( /* what |"), None);
}

fn in_block(s: &str) -> Option<InBlock> {
    let at = s.find('|').unwrap();
    in_block_string(&s.replace('|', ""), at)
}

fn at(field: &str, bracket: u8, key: Option<Option<&str>>, from: usize) -> InBlock {
    InBlock {
        field: Some(field.to_string()),
        bracket,
        key: key.map(|k| k.map(str::to_string)),
        from,
    }
}

#[test]
fn where_a_string_in_a_block_definition_stands() {
    // A `when`'s property, then its value.
    let s = "Block(name: \"g:x\", states: [(when: (props: {\"st|";
    assert_eq!(in_block(s), Some(at("props", b'{', None, s.len() - 3)));
    let s = "Block(states: [(when: (props: {\"stage\": \"|";
    assert_eq!(
        in_block(s),
        Some(at("props", b'{', Some(Some("stage")), s.len() - 1))
    );
    // The next key, after a `,`.
    let s = "Block(states: [(when: (props: {\"stage\": \"2\", \"|";
    assert_eq!(in_block(s), Some(at("props", b'{', None, s.len() - 1)));
    // A setting's name, and a state's loot table inside `Some(`.
    let s = "Block(
  settings: { \"gr|";
    assert_eq!(in_block(s), Some(at("settings", b'{', None, s.len() - 3)));
    let s = "Block(states: [(when: (props: {\"stage\": \"2\"}), loot: Some(\"|";
    assert_eq!(in_block(s), Some(at("loot", b'(', None, s.len() - 1)));
    // Not in a string, or in a comment.
    assert_eq!(in_block("Block(name: |"), None);
    assert_eq!(
        in_block(
            "Block(
  // \"st|"
        ),
        None
    );
}
