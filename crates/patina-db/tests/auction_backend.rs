//! Rung 10's backend: a map is declared as the engine's list of `{ key, value }`
//! rows, a player and a moment in it carry their roles at their paths, and a map's
//! part travels through the linked module and back as those rows, in the order the
//! entries were added [A5, Q2]. Run against a scripted host. Fails without an
//! engine.

mod review_backend_support;

use patina_host::Value;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// A field kind as text: `List({key: I64, value: I64})`.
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
        Value::Variant(n, Some(inner)) => format!("{n}({})", kind(inner)),
        other => format!("{other:?}"),
    }
}

const BOOK: &str = "struct Entry {
    who: Player
    score: int
    at: Moment
}

component Book {
    var entries: [int: Entry] = [:]
    var seen = 0

    on use(other) {
        seen = entries.count
    }
}
";

#[test]
fn a_map_is_declared_as_rows_with_roles_at_their_paths() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("book.pta", BOOK)]));
    let decls = declared(&backend, &linked);
    let schema = schema_of(&decls, "book");
    let entries = &schema.iter().find(|(n, _)| n == "entries").unwrap().1;
    assert_eq!(
        kind(entries),
        "List({key: I64, value: {who: {hi: U64, lo: U64}, score: I64, at: I64}})"
    );
    let mut roles = Vec::new();
    for r in items(at(&decls, "script.field_roles")) {
        let role = match at(r, "role") {
            Value::Variant(n, _) => n.clone(),
            other => format!("{other:?}"),
        };
        roles.push((text(at(r, "field")).to_string(), role));
    }
    assert!(
        roles.contains(&("entries.value.who".into(), "Player".into())),
        "{roles:?}"
    );
    assert!(
        roles.contains(&("entries.value.at".into(), "Moment".into())),
        "{roles:?}"
    );
    // An empty map is declared as an empty list, and `seen` as 0.
    assert_eq!(default_of(&decls, "book"), [0, 0]);
}

const TALLY: &str = "component Tally {
    var scores: [int: int] = [:]
    var seen = 0

    on use(other) {
        let n = (scores[1] ?? 0) + 1
        scores[1] = n
        scores[2] = n * 10
        seen = scores.count * 100 + (scores[1] ?? 0)
    }
}
";

#[test]
fn a_maps_part_travels_as_its_rows() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("tally.pta", TALLY)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.parts.insert((4, part("tally")), default_of(&decls, "tally"));
    let mut run = Run::new(&linked, h);
    run.dispatch("Tally", "use", (4, 40), (5, 50)).unwrap();
    // Two rows, `{1: 1}` then `{2: 10}`, and `seen`.
    let first = Bytes::default()
        .uint(2)
        .int(1)
        .int(1)
        .int(2)
        .int(10)
        .int(201)
        .done();
    assert_eq!(run.host().parts[&(4, part("tally"))], first);
    // Read back, changed in place, written in the same order.
    run.dispatch("Tally", "use", (4, 40), (5, 50)).unwrap();
    let second = Bytes::default()
        .uint(2)
        .int(1)
        .int(2)
        .int(2)
        .int(20)
        .int(202)
        .done();
    assert_eq!(run.host().parts[&(4, part("tally"))], second);
}
