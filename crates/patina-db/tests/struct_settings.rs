//! A struct setting [the owner's decision, 2026-12-05]: a `let` of a struct type
//! whose default is the struct written out, `let rule: Rule = Rule(count: 3,
//! delay: 2s)`, the fields left out at the struct's defaults. Declared to the
//! engine as settings are, a record of its fields in the settings part, its
//! default bytes the written-out value; read into the run when code reads it, the
//! entity's own bytes when it has a settings part. A struct of anything but values
//! written out, a field with no default left out, and a default that isn't the
//! struct written out are refused with words. Run against a scripted host; fails
//! without an engine. (The inspector's form for one waits for the Studio.)

mod review_backend_support;

use patina_host::Value;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const WARDEN: &str = "enum Mode { calm, angry }

struct Inner {
    level: int = 2
    tag: string = \"x\"
}

struct Rule {
    count: int
    delay: time = 5s
    loud: bool = false
    mode: Mode = .calm
    inner: Inner
}

component Warden {
    let rule: Rule = Rule(count: 3, delay: 2s, inner: Inner(level: 7))
    let other = Rule(count: 1, mode: .angry, inner: Inner(tag: \"yz\"))
    var seen = 0

    on use(by) {
        seen = rule.count + other.count * 10 + rule.inner.level * 100 + other.inner.level * 1000
        if rule.delay == 2s && other.delay == 5s { seen += 10000 }
        if other.mode == .angry && rule.mode == .calm { seen += 100000 }
        if rule.inner.tag == \"x\" && other.inner.tag == \"yz\" { seen += 1000000 }
        if !rule.loud { seen += 10000000 }
    }
}
";

fn seen(n: i64) -> Vec<u8> {
    Bytes::default().int(n).done()
}

/// A field kind as text: `{count: I64, …}`.
fn kind(v: &Value) -> String {
    match v {
        Value::Variant(n, None) => n.clone(),
        Value::Variant(n, Some(inner)) if n == "Record" => {
            let fields: Vec<String> = items(inner)
                .iter()
                .map(|f| format!("{}: {}", text(at(f, "name")), kind(at(f, "kind"))))
                .collect();
            format!("{{{}}}", fields.join(", "))
        }
        Value::Variant(n, Some(_)) => n.clone(),
        other => format!("{other:?}"),
    }
}

/// `rule`'s bytes: count, delay, loud, mode, then its `Inner`'s level and tag.
fn rule_bytes(count: i64, delay: f64, loud: bool, mode: u64, level: i64, tag: &str) -> Bytes {
    Bytes::default()
        .int(count)
        .float(delay)
        .byte(u8::from(loud))
        .uint(mode)
        .int(level)
        .text(tag)
}

#[test]
fn a_struct_setting_is_declared_as_a_record_with_its_written_default() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("warden.pta", WARDEN)]));
    let decls = declared(&backend, &linked);
    let schema = schema_of(&decls, "warden--settings");
    let kinds: Vec<(String, String)> = schema.iter().map(|(n, k)| (n.clone(), kind(k))).collect();
    let record =
        "{count: I64, delay: F64, loud: Bool, mode: Enum, inner: {level: I64, tag: String}}";
    assert_eq!(
        kinds,
        [
            ("rule".to_string(), record.to_string()),
            ("other".to_string(), record.to_string()),
        ]
    );
    // The written-out fields, and the struct's defaults for the rest.
    let mut want = rule_bytes(3, 2.0, false, 0, 7, "x").done();
    want.extend(rule_bytes(1, 5.0, false, 1, 2, "yz").done());
    assert_eq!(default_of(&decls, "warden--settings"), want);
}

/// An entity with no settings part reads the declared defaults.
#[test]
fn a_struct_setting_the_entity_lacks_reads_its_declared_default() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("warden.pta", WARDEN)]));
    let mut h = Scripted::new();
    h.parts.insert((4, part("warden")), seen(0));
    let mut run = Run::new(&linked, h);
    run.dispatch("Warden", "use", (4, 40), (5, 50)).unwrap();
    // 3 + 10 + 700 + 2000, the delays, the modes, the tags, not loud.
    assert_eq!(
        run.host().parts[&(4, part("warden"))],
        seen(3 + 10 + 700 + 2000 + 10000 + 100000 + 1000000 + 10000000)
    );
}

/// An entity's own settings replace the declared ones, field by field as the
/// engine holds them.
#[test]
fn a_struct_setting_reads_what_the_entity_holds() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("warden.pta", WARDEN)]));
    let mut h = Scripted::new();
    h.parts.insert((4, part("warden")), seen(0));
    let mut bytes = rule_bytes(4, 2.0, true, 1, 9, "x").done();
    bytes.extend(rule_bytes(2, 1.0, false, 1, 5, "q").done());
    h.parts.insert((4, part("warden--settings")), bytes);
    let mut run = Run::new(&linked, h);
    run.dispatch("Warden", "use", (4, 40), (5, 50)).unwrap();
    // 4 + 20 + 900 + 5000; the second's delay isn't 5s, the first's mode is angry,
    // its tag is no longer "yz", and the first is loud.
    assert_eq!(
        run.host().parts[&(4, part("warden"))],
        seen(4 + 20 + 900 + 5000)
    );
}

// ---- What is refused ------------------------------------------------------------------

fn errors_of(src: &str) -> Vec<(&'static str, String)> {
    let Some(backend) = backend() else {
        return vec![];
    };
    build(&backend, &[("warden.pta", src)])
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

fn warden(structs: &str, member: &str) -> String {
    format!("{structs}\ncomponent Warden {{\n    {member}\n}}\n")
}

const RULE: &str = "struct Rule {\n    count: int\n    delay: time = 5s\n}\n";

#[test]
fn a_struct_settings_default_is_the_struct_written_out() {
    // A field with no default is written.
    assert_eq!(
        errors_of(&warden(RULE, "let rule: Rule = Rule(delay: 1s)")),
        [("P0433", "this `Rule` needs its `count`".to_string())]
    );
    // Each value labelled, a field the struct has, once.
    assert_eq!(
        errors_of(&warden(RULE, "let rule: Rule = Rule(3)"))[0].0,
        "P0430"
    );
    assert_eq!(
        errors_of(&warden(RULE, "let rule: Rule = Rule(count: 3, cuont: 4)")),
        [("P0431", "`Rule` has no field `cuont`".to_string())]
    );
    assert_eq!(
        errors_of(&warden(RULE, "let rule: Rule = Rule(count: 3, count: 4)")),
        [("P0432", "`count` is given twice".to_string())]
    );
    // Values written out, of the field's type.
    assert_eq!(
        errors_of(&warden(RULE, "let rule: Rule = Rule(count: 3, delay: 2m)"))[0].0,
        "P0301"
    );
    assert_eq!(
        errors_of(&warden(RULE, "let rule: Rule = Rule(count: 1 + 2)"))[0].0,
        "P0409"
    );
    // Not the struct written out.
    assert_eq!(errors_of(&warden(RULE, "let rule: Rule = 3"))[0].0, "P0409");
    // No default at all.
    assert_eq!(errors_of(&warden(RULE, "let rule: Rule"))[0].0, "P0410");
}

#[test]
fn a_struct_of_anything_but_values_written_out_is_no_setting() {
    let e = errors_of(&warden(
        "struct Post {\n    at: Vec3\n    n: int = 0\n}\n",
        "let post: Post = Post(at: Vec3(1, 2, 3))",
    ));
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(e[0].0, "P0418");
    assert!(
        e[0].1
            .starts_with("a struct setting holds values written out"),
        "{e:?}"
    );
    // A struct setting that may be `none` isn't built.
    assert_eq!(
        errors_of(&warden(RULE, "let rule: Rule? = none"))[0].0,
        "P0414"
    );
}
