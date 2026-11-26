use super::{Before, Open, before};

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
