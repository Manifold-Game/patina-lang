use super::*;

fn rows(l: &ShapeLedger) -> String {
    l.text()[LEDGER_HEADER.len()..].to_string()
}

fn parsed(text: &str) -> ShapeLedger {
    ShapeLedger::parse(text).unwrap()
}

#[test]
fn shapes_get_new_versions_only_when_they_change() {
    let mut l = ShapeLedger::default();
    assert_eq!(l.record("counter--public", "clicks:int", "I64"), Ok(1));
    assert_eq!(l.record("counter--public", "clicks:int", "I64"), Ok(1));
    assert_eq!(
        l.record("counter--public", "clicks:int,best:int", "I64;I64"),
        Ok(2)
    );
    assert_eq!(parsed(&l.text()), l);
}

/// D09: a build looks its versions up. A shape no release had is a draft one
/// past the newest row, the same draft however the shape moves again, and the
/// ledger is not changed; a publish records it.
#[test]
fn a_changed_shape_is_a_draft_of_the_next_version_and_the_ledger_is_unchanged() {
    let l = parsed("c--public 1 a:int I64\n");
    let before = l.text();
    let released = Persist {
        version: 1,
        draft: false,
    };
    let draft = Persist {
        version: 2,
        draft: true,
    };
    assert_eq!(l.version("c--public", "a:int", "I64"), Ok(released));
    assert_eq!(l.version("c--public", "a:int,b:int", "I64;I64"), Ok(draft));
    assert_eq!(
        l.version("c--public", "a:int,b:float", "I64;F64"),
        Ok(draft)
    );
    // Back to the release's shape: the release.
    assert_eq!(l.version("c--public", "a:int", "I64"), Ok(released));
    assert_eq!(l.text(), before);
    // A part no release had starts at a draft of 1.
    let first = Persist {
        version: 1,
        draft: true,
    };
    assert_eq!(l.version("d--public", "x:int", "I64"), Ok(first));
    // A publish records the draft, and the shape is that release from then on.
    let mut l = l;
    assert_eq!(l.record("c--public", "a:int,b:float", "I64;F64"), Ok(2));
    assert_eq!(
        l.version("c--public", "a:int,b:float", "I64;F64"),
        Ok(Persist {
            version: 2,
            draft: false
        })
    );
    assert_eq!(
        rows(&l),
        "c--public 1 a:int I64\nc--public 2 a:int,b:float I64;F64\n"
    );
}

#[test]
fn kinds_alone_raise_a_version() {
    let mut l = ShapeLedger::default();
    assert_eq!(l.record("k--public", "phase:Phase", "Enum(a|b)"), Ok(1));
    assert_eq!(l.record("k--public", "phase:Phase", "Enum(a|b|c)"), Ok(2));
    assert_eq!(l.record("k--public", "phase:Phase", "Enum(a|b|c)"), Ok(2));
    assert_eq!(
        rows(&l),
        "k--public 1 phase:Phase Enum(a|b)\nk--public 2 phase:Phase Enum(a|b|c)\n"
    );
}

#[test]
fn a_row_without_kinds_is_adopted_once() {
    let mut l = parsed("counter 1 \ncounter--public 3 clicks:int\n");
    assert_eq!(l.record("counter", "", "-"), Ok(1));
    assert_eq!(l.record("counter--public", "clicks:int", "I64"), Ok(3));
    assert_eq!(rows(&l), "counter 1  -\ncounter--public 3 clicks:int I64\n");
    assert_eq!(parsed(&l.text()), l);
    // An optional plain enum was a number to the compiler that wrote such a row.
    let mut l = parsed("c--public 1 mode:Mode?\n");
    assert_eq!(
        l.record("c--public", "mode:Mode?", "Option(Enum(a|b))"),
        Ok(2)
    );
    // An optional enum with values was declared as it is now.
    let mut l = parsed("c--public 1 stop:Stop?\n");
    let kinds = "Option(Enum(never|after(t:F64)))";
    assert_eq!(l.record("c--public", "stop:Stop?", kinds), Ok(1));
}

#[test]
fn the_next_version_is_one_past_the_highest() {
    // A version skipped, and a shape gone back to an older one.
    let mut l = parsed("c--public 1 a:int I64\nc--public 4 a:int,b:int I64;I64\n");
    assert_eq!(l.record("c--public", "a:int", "I64"), Ok(5));
    let mut l = parsed("c 65535 a:int I64\n");
    assert_eq!(l.record("c", "a:int", "I64"), Ok(65535));
    assert_eq!(
        l.record("c", "b:int", "I64"),
        Err("`c` has had 65535 saved shapes, the most a part can have".to_string())
    );
}

#[test]
fn a_line_that_is_no_row_is_an_error_at_its_line() {
    let at = |text: &str| ShapeLedger::parse(text).unwrap_err().line;
    assert_eq!(at("counter 1 \n<<<<<<< HEAD\ncounter--public 1 a:int\n"), 2);
    assert_eq!(at("counter 1 \n=======\n"), 2);
    assert_eq!(at(">>>>>>> theirs\n"), 1);
    assert_eq!(at("counter one a:int\n"), 1);
    assert_eq!(at("counter 0 a:int\n"), 1);
    assert_eq!(at("counter 1 a:int I64 more\n"), 1);
    assert_eq!(at("counter\n"), 1);
    // Comments, blank lines and either kind of line end are fine; a part with
    // no fields may have lost its trailing space to an editor.
    let l = parsed("# a note\r\n\r\ncounter 1\r\ncounter--public 1 a:int I64\r\n");
    assert_eq!(l.rows("counter"), [(1, String::new())]);
    assert_eq!(
        l.newest("counter--public").unwrap().kinds.as_deref(),
        Some("I64")
    );
}

#[test]
fn a_version_twice_is_one_row_or_an_error() {
    let l = parsed("c 1 a:int\nc 1 a:int I64\nc 1 a:int I64\n");
    assert_eq!(rows(&l), "c 1 a:int I64\n");
    let e = ShapeLedger::parse("c 1 a:int I64\nc 2 a:int,b:int I64;I64\nc 2 a:int,t:int I64;I64\n")
        .unwrap_err();
    assert_eq!(e.line, 3);
    assert!(
        e.message.starts_with(
            "version 2 of `c` is recorded twice, as `a:int,b:int` (line 2) and as `a:int,t:int`"
        ),
        "{e}"
    );
    let e = ShapeLedger::parse("c 1 p:Phase Enum(a|b)\nc 1 p:Phase Enum(a|b|c)\n").unwrap_err();
    assert!(
        e.message
            .contains("as `p:Phase Enum(a|b)` (line 1) and as `p:Phase Enum(a|b|c)`"),
        "{e}"
    );
    let e = ShapeLedger::parse("c 2 a:int\nc 1 b:int\n").unwrap_err();
    assert_eq!(
        (e.line, e.message.as_str()),
        (
            2,
            "version 1 of `c` comes after version 2 (line 1): a part's rows go from its oldest version to its newest"
        )
    );
}

#[test]
fn kinds_are_spelled_from_the_declared_value() {
    let case = |name: &str, fields: Vec<Value>| {
        Value::record([("name", Value::str(name)), ("fields", Value::List(fields))])
    };
    let field =
        |name: &str, kind: Value| Value::record([("name", Value::str(name)), ("kind", kind)]);
    let plain = Value::variant(
        "Enum",
        Value::List(vec![case("a", vec![]), case("b", vec![])]),
    );
    assert_eq!(kind_text(&plain), "Enum(a|b)");
    let record = Value::variant(
        "Record",
        Value::List(vec![
            field("x", Value::unit("I64")),
            field("y", Value::unit("F64")),
        ]),
    );
    assert_eq!(
        kind_text(&Value::variant("Option", record.clone())),
        "Option(Record(x:I64|y:F64))"
    );
    let with_values = Value::variant(
        "Enum",
        Value::List(vec![
            case("never", vec![]),
            case("after", vec![field("t", Value::unit("F64"))]),
        ]),
    );
    assert_eq!(kind_text(&with_values), "Enum(never|after(t:F64))");
    assert_eq!(
        kind_text(&Value::variant("AssetRef", Value::str("manifold:item"))),
        "AssetRef(manifold:item)"
    );
    let schema = vec![
        ("n".to_string(), Value::unit("I64")),
        ("p".to_string(), record),
    ];
    assert_eq!(kinds_text(&schema), "I64;Record(x:I64|y:F64)");
    assert_eq!(kinds_text(&[]), "-");
}
