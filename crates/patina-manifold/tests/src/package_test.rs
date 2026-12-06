use super::*;
use patina_backend::ShapeLedger;

/// The rows from before kinds were recorded, read as Manifold's older compiler
/// declared them [R9-4].
#[test]
fn a_row_without_kinds_is_this_compilers_unless_it_declared_otherwise() {
    let record = |text: &str, shape: &str, kinds: &str, retagged: bool| {
        let mut l = ShapeLedger::parse(text).unwrap();
        l.record_with("c--public", shape, kinds, &[], kindless(kinds, retagged))
    };
    // An optional plain enum was a number to the compiler that wrote such a row.
    let plain = "Option(Enum(a|b))";
    assert_eq!(
        record("c--public 1 mode:Mode?\n", "mode:Mode?", plain, false),
        Ok(2)
    );
    // An optional enum with values was declared as it is now.
    let with_values = "Option(Enum(never|after(t:F64)))";
    assert_eq!(
        record("c--public 1 stop:Stop?\n", "stop:Stop?", with_values, false),
        Ok(1)
    );
    // An optional of a niche a screen reads is the engine's `Option` now.
    assert_eq!(
        record(
            "c--public 1 task:Task?\n",
            "task:Task?",
            "Option(I64)",
            true
        ),
        Ok(2)
    );
    assert_eq!(
        record(
            "c--public 1 task:Task?\n",
            "task:Task?",
            "Option(I64)",
            false
        ),
        Ok(1)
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
