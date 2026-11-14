//! Reads Manifold's real host bundle from the engine checkout linked at `engine/`
//! (or `PATINA_MANIFOLD_ENGINE`), and checks the pieces the compiler relies on.
//! Without an engine it fails; `PATINA_SKIP_ENGINE_TESTS=1` is the one way to skip it, and
//! it says that nothing was checked (the rule of `patina-db`'s tests).

use std::path::PathBuf;

use patina_host::schema::{Payload, Ty};
use patina_host::{HostBundle, Value};

fn engine() -> Option<PathBuf> {
    let path = std::env::var_os("PATINA_MANIFOLD_ENGINE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../engine"));
    if path.join("crates/manifold-wasm-abi/wit/host.json").exists() {
        return Some(path);
    }
    if std::env::var_os("PATINA_SKIP_ENGINE_TESTS").is_some_and(|v| v == "1") {
        eprintln!("PATINA_SKIP_ENGINE_TESTS=1: skipped, nothing checked");
        return None;
    }
    panic!(
        "no engine: set PATINA_MANIFOLD_ENGINE to a Manifold checkout (or link one at engine/); \
         PATINA_SKIP_ENGINE_TESTS=1 skips the tests that need it"
    );
}

#[test]
fn manifold_bundle_reads() {
    let Some(engine) = engine() else { return };
    let bundle = HostBundle::read_manifold_checkout(&engine).expect("the bundle reads");
    // host.json: the use event and tell.
    let interacted = bundle.description.event("Entity", "interacted").unwrap();
    assert_eq!(interacted.channel, "entity");
    let tell = bundle.description.member("Player", "tell").unwrap();
    assert_eq!(tell.function, "manifold:entity/messages#tell");
    // Payload schemas: the event variant the bit names.
    let v = bundle.schemas.variant("EntityEvent", "Interacted").unwrap();
    assert!(matches!(v.payload, Payload::Struct(_)));
    let decl = &bundle.schemas.payloads["mod-declarations"];
    assert!(decl.envelope.unwrap() >= 14);
    // Declarations encode from a nearly empty value: everything else defaults.
    let bytes = patina_host::value::encode_payload(
        &bundle.schemas,
        "mod-declarations",
        &Value::record([
            (
                "format_version",
                Value::Uint(u64::from(decl.envelope.unwrap())),
            ),
            ("start_context_version", Value::Uint(1)),
        ]),
    )
    .unwrap();
    assert_eq!(bytes[0], decl.envelope.unwrap() as u8);
    let back = patina_host::value::decode(&bundle.schemas, &decl.shape, &bytes).unwrap();
    assert_eq!(back.field("start_context_version"), Some(&Value::Uint(1)));
    // Signatures and WIT.
    assert!(
        bundle
            .signature("manifold:entity/messages", "tell")
            .unwrap()
            .starts_with("sig1:")
    );
    let resolve = bundle.wit.resolve().expect("the WIT resolves");
    assert!(
        resolve
            .packages
            .iter()
            .any(|(_, p)| p.name.namespace == "manifold")
    );
    let _ = Ty::Prim(patina_host::schema::Prim::U8);
}

/// Manifold's own table (second engine wave): the seven kinds a player's machine
/// knows, and the three only the server does. Every kind with a registry is named.
#[test]
fn manifold_says_which_asset_kinds_predicted_code_resolves() {
    let Some(engine) = engine() else { return };
    let bundle = HostBundle::read_manifold_checkout(&engine).expect("the bundle reads");
    let d = &bundle.description;
    let table = d.assets_predicted.as_ref().expect("the table");
    for kind in d.assets.keys() {
        assert!(table.contains_key(kind), "`{kind}` is in the table");
    }
    for kind in [
        "block",
        "damage_type",
        "effect",
        "item",
        "prefab",
        "sound",
        "tag",
    ] {
        assert!(d.asset_predicted(kind), "{kind}");
    }
    for kind in ["amount", "loot_table", "team_kind"] {
        assert!(!d.asset_predicted(kind), "{kind}");
    }
}
