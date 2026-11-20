//! A `let` list is a setting [T3; rung 12, "a `let` list is a setting", decided A
//! under the owner's delegation, 2026-11-16]: a list of values written out
//! (assets, numbers, enum cases), stored as the component's settings part, read
//! into the run when code reads it, and asked `contains`. Declared to the engine as
//! a `List` of its items' kind; a list of assets declares its keys as data (E21).
//! A `var` list, and a `let` list of placed things or entities, stay refused with
//! words. Run against a scripted host; fails without an engine.

mod review_backend_support;

use patina_host::Value;
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const MAGPIE: &str = "enum Mood { calm, cross, sleepy }

component Hoard {
    let liked: [Item] = [@base:copper_coin, @base:diamond]
    let lucky: [int] = [3, 7]
    let moods = [Mood.calm, Mood.sleepy]
    let reach: [distance] = []
    var seen = 0

    on use(other) {
        if liked.contains(@base:diamond) { seen += 1 }
        if liked.contains(@base:glass_bead) { seen += 10 }
        if lucky.contains(7) { seen += 100 }
        if lucky.contains(4) { seen += 1000 }
        if moods.contains(.sleepy) { seen += 10000 }
        if reach.contains(1m) { seen += 100000 }
        seen += liked.count * 1000000
    }
}
";

fn seen(n: i64) -> Vec<u8> {
    Bytes::default().int(n).done()
}

/// `entity.asset-key`: ok(some(key)), the key `keys` gives the dense id.
fn asset_keys(h: &mut Scripted, keys: &'static [(i32, &'static str)]) {
    h.on("manifold:entity/entity#asset-key", move |cx, args| {
        let id = args[2].i32();
        let key = keys
            .iter()
            .find(|(k, _)| *k == id)
            .map(|(_, key)| *key)
            .unwrap_or_else(|| panic!("no key for dense id {id}"));
        let rp = args[3].i32() as u32;
        cx.u8(rp, 0);
        cx.list_at(rp + 4, 1, 4, key.as_bytes());
        Ok(vec![])
    });
}

fn declared_default_data(decls: &Value, local: &str) -> Option<String> {
    for manifest in items(at(decls, "server")) {
        for c in items(at(manifest, "components")) {
            if text(at(c, "local_id")) == local {
                return match c.field("default_data") {
                    Some(Value::Option(Some(d))) => Some(text(d).to_string()),
                    _ => None,
                };
            }
        }
    }
    panic!("no part `{local}` declared");
}

#[test]
fn a_list_setting_is_declared_as_a_list_of_its_items() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("hoard.pta", MAGPIE)]));
    let decls = declared(&backend, &linked);
    let schema = schema_of(&decls, "hoard--settings");
    let kind = |name: &str| schema.iter().find(|(n, _)| n == name).unwrap().1.clone();
    let list_of = |v: &Value| match v {
        Value::Variant(name, Some(inner)) if name == "List" => (**inner).clone(),
        other => panic!("a list wanted: {other:?}"),
    };
    assert!(
        matches!(list_of(&kind("liked")), Value::Variant(n, Some(_)) if n == "AssetRef"),
        "{:?}",
        kind("liked")
    );
    assert!(matches!(list_of(&kind("lucky")), Value::Variant(n, None) if n == "I64"));
    assert!(matches!(list_of(&kind("moods")), Value::Variant(n, Some(_)) if n == "Enum"));
    assert!(matches!(list_of(&kind("reach")), Value::Variant(n, None) if n == "F64"));
    // The bytes: the items written out, but an asset list's, whose keys are data.
    assert_eq!(
        default_of(&decls, "hoard--settings"),
        Bytes::default()
            .uint(0)
            .uint(2)
            .int(3)
            .int(7)
            .uint(2)
            .uint(0)
            .uint(2)
            .uint(0)
            .done()
    );
    assert_eq!(
        declared_default_data(&decls, "hoard--settings").as_deref(),
        Some(r#"(liked: ["base:copper_coin", "base:diamond"])"#)
    );
}

/// An entity with no settings part reads the declared items.
#[test]
fn a_list_setting_the_entity_lacks_reads_its_declared_items() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("hoard.pta", MAGPIE)]));
    let mut h = Scripted::new();
    h.parts.insert((4, part("hoard")), seen(0));
    let mut run = Run::new(&linked, h);
    run.dispatch("Hoard", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(run.host().parts[&(4, part("hoard"))], seen(2_010_101));
    // No key was asked: the declared keys are the run's own.
    assert!(
        run.host()
            .asked("manifold:entity/entity#asset-key")
            .is_empty()
    );
}

/// An entity's own settings replace the declared lists, an asset's key from its
/// dense id.
#[test]
fn a_list_setting_reads_what_the_entity_holds() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("hoard.pta", MAGPIE)]));
    let mut h = Scripted::new();
    h.parts.insert((4, part("hoard")), seen(0));
    h.parts.insert(
        (4, part("hoard--settings")),
        Bytes::default()
            // liked: glass bead, copper coin, gold nugget
            .uint(3)
            .uint(11)
            .uint(9)
            .uint(10)
            // lucky: 4
            .uint(1)
            .int(4)
            // moods: none
            .uint(0)
            // reach: 1m
            .uint(1)
            .float(1.0)
            .done(),
    );
    asset_keys(
        &mut h,
        &[
            (9, "base:copper_coin"),
            (10, "base:gold_nugget"),
            (11, "base:glass_bead"),
        ],
    );
    let mut run = Run::new(&linked, h);
    run.dispatch("Hoard", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(run.host().parts[&(4, part("hoard"))], seen(3_101_010));
    assert_eq!(
        run.host()
            .asked("manifold:entity/entity#asset-key")
            .iter()
            .map(|a| a.args[2])
            .collect::<Vec<_>>(),
        [Val::I32(11), Val::I32(9), Val::I32(10)],
        "each item's dense id, once"
    );
}

// ---- What stays refused --------------------------------------------------------------

fn errors_of(src: &str) -> Vec<(&'static str, String)> {
    let Some(backend) = backend() else {
        return vec![];
    };
    build(&backend, &[("hoard.pta", src)])
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

fn hoard(member: &str) -> String {
    format!("component Hoard {{\n    {member}\n}}\n")
}

#[test]
fn a_list_of_placed_things_or_entities_is_refused() {
    for (member, holds) in [
        ("let spots: [Marker] = []", "a Marker"),
        ("let pals: [Entity] = []", "an Entity"),
        ("let names: [string] = [\"a\"]", "a string"),
    ] {
        assert_eq!(
            errors_of(&hoard(member)),
            [(
                "P0418",
                format!(
                    "a list setting holds values written out: assets, numbers or enum cases, and this holds {holds}"
                )
            )],
            "{member}"
        );
    }
}

#[test]
fn a_list_setting_says_what_it_holds() {
    assert_eq!(
        errors_of(&hoard("let liked = []")),
        [("P0418", "an empty list says what it holds".to_string())]
    );
    assert_eq!(
        errors_of(&hoard("let lucky = [3, @base:diamond]")),
        [(
            "P0301",
            "this list holds an int, and this is an Item".to_string()
        )]
    );
    assert_eq!(
        errors_of(&hoard("let lucky: [Item] = [3]")),
        [(
            "P0301",
            "this list holds an Item, and this is an int".to_string()
        )]
    );
}

/// A `var` list is kept since lang-core-2 (stage 2); one of something unique is
/// still refused.
#[test]
fn a_var_list_is_kept() {
    assert!(errors_of(&hoard("var lucky: [int] = [3, 7]")).is_empty());
    let e = errors_of(&hoard("var lucky: [Item] = []"));
    assert_eq!(
        e,
        [(
            "P0407",
            "a component var can't be a [Item] in this compiler yet".to_string()
        )]
    );
}

#[test]
fn contains_takes_one_value_of_the_lists_items() {
    let body = |line: &str| {
        format!(
            "component Hoard {{\n    let lucky: [int] = [3]\n    var seen = 0\n    on use(other) {{\n        {line}\n    }}\n}}\n"
        )
    };
    // A closure is no value: it is said where it is written.
    assert_eq!(
        errors_of(&body("if lucky.contains(x => x == 3) { seen += 1 }")),
        [(
            "P0914",
            "a closure goes where a list function takes one, or in a `let` that keeps it, in this compiler"
                .to_string()
        )]
    );
    assert_eq!(
        errors_of(&body("if lucky.contains() { seen += 1 }")),
        [("P0916", "`contains` takes one value, bare".to_string())]
    );
    assert_eq!(
        errors_of(&body("if lucky.contains { seen += 1 }"))[0].0,
        "P0212"
    );
    let wrong = errors_of(&body("if lucky.contains(@base:diamond) { seen += 1 }"));
    assert_eq!(wrong.len(), 1, "{wrong:#?}");
    assert_eq!(wrong[0].0, "P0301", "{wrong:#?}");
}
