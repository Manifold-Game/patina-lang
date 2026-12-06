//! TIER-2 D8: a component syncs a list of structs in the shape a screen repeats a row
//! over. The test mod `tests/mods/patina-screen-rows` (its e2e is
//! `e2e/manifold/tests/screen_rows.rs`) built against Manifold's real host bundle: its
//! owner's part declares `offers` as the engine's list of records, each field by the
//! struct's own name and kind, so a row binds `o.name` and `o.cost`; the list starts
//! empty, and the owner's machine is sent it. Fails without an engine.

mod review_backend_support;

use patina_host::Value;
use review_backend_support::*;

/// A field kind as text: `List({kind: String, cost: I64})`.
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

fn shop() -> String {
    read("tests/mods/patina-screen-rows/scripts/shop.pta")
}

#[test]
fn a_synced_list_of_structs_is_declared_as_records_by_field_name() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("shop.pta", &shop())]));
    let decls = declared(&backend, &linked);
    let fields: Vec<(String, String)> = schema_of(&decls, "shop--owner")
        .iter()
        .map(|(n, k)| (n.clone(), kind(k)))
        .collect();
    assert_eq!(
        fields,
        [
            ("charge".to_string(), "I64".to_string()),
            (
                "offers".to_string(),
                "List({kind: String, name: String, cost: I64})".to_string()
            ),
            ("picked".to_string(), "String".to_string()),
        ],
        "the owner's part: a row binds `o.kind`, `o.name` and `o.cost`"
    );
    // The server's own var is not in it.
    let server: Vec<String> = schema_of(&decls, "shop")
        .iter()
        .map(|(n, _)| n.clone())
        .collect();
    assert_eq!(server, ["bought"]);
    // It starts as 100, an empty list, and "".
    assert_eq!(default_of(&decls, "shop--owner"), [200, 1, 0, 0]);
}

/// The owner's part is sent (the engine sends a `--owner` part to the machine that
/// controls the entity, and to no other), which is where the screen reads it; the
/// server's own part is not.
#[test]
fn the_owners_part_is_sent_and_the_servers_is_not() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("shop.pta", &shop())]));
    let decls = declared(&backend, &linked);
    let mut seen = Vec::new();
    for manifest in items(at(&decls, "server")) {
        for c in items(at(manifest, "components")) {
            let replication = match at(c, "replication") {
                Value::Variant(n, _) => n.clone(),
                other => format!("{other:?}"),
            };
            seen.push((text(at(c, "local_id")).to_string(), replication));
        }
    }
    seen.sort();
    assert_eq!(
        seen,
        [
            ("shop".to_string(), "ServerOnly".to_string()),
            ("shop--owner".to_string(), "Replicated".to_string()),
        ]
    );
}
