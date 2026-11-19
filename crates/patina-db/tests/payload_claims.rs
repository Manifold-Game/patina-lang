//! N06 (the engine's D07): a mod's declarations (v16) claim the payload shapes it was
//! built against, so an engine whose shape of one differs refuses the mod at load
//! instead of misreading its bytes. The compiler claims each `track` payload its code
//! encodes or decodes: those whose bytes cross a function the module imports (the
//! contract's `sites`), and those of a resource a system reads. Checked here against
//! an oracle that reads the built core's imports with wasmparser, and against the
//! hashes `host.json` publishes. Fails without an engine.

mod review_backend_support;

use std::collections::BTreeSet;
use std::sync::Arc;

use patina_host::Value;
use patina_manifold::Backend;
use review_backend_support::*;

const COUNTER: &str = "component Counter {
    sync var clicks = 0

    on use(by: Player) {
        clicks += 1
        by.tell(\"{clicks}\")
    }
}
";

const WAITS: &str = "component Slow {
    var done = 0

    on use(other) {
        wait 2s
        done += 1
    }
}
";

/// The claims a build's declarations make: each payload's id and hash, in order.
fn claims(backend: &Backend, linked: &patina_manifold::Linked) -> Vec<(String, String)> {
    items(at(&declared(backend, linked), "payloads"))
        .iter()
        .map(|c| {
            (
                text(at(c, "schema")).to_string(),
                text(at(c, "hash")).to_string(),
            )
        })
        .collect()
}

/// The functions the core imports, as (interface without its version, function).
fn imports(core: &[u8]) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    for p in wasmparser::Parser::new(0).parse_all(core) {
        if let wasmparser::Payload::ImportSection(r) = p.unwrap() {
            for i in r.into_imports() {
                let i = i.unwrap();
                let iface = i.module.split('@').next().unwrap().to_string();
                out.insert((iface, i.name.to_string()));
            }
        }
    }
    out
}

/// What the claims must be for a core with no client system: every track payload
/// with a site among its imports, by id, with the contract's hash.
fn oracle(backend: &Backend, core: &[u8]) -> Vec<(String, String)> {
    let imported = imports(core);
    backend
        .bundle
        .schemas
        .payloads
        .iter()
        .filter_map(|(id, def)| {
            let hash = def.hash.clone()?;
            def.site_functions()
                .any(|(i, f)| imported.contains(&(i.to_string(), f.to_string())))
                .then(|| (id.clone(), hash))
        })
        .collect()
}

#[test]
fn a_mod_claims_the_payloads_its_imports_carry_and_no_others() {
    let Some(backend) = backend() else { return };
    for (name, src) in [("counter", COUNTER), ("waits", WAITS)] {
        let linked = linked(build(&backend, &[("mod.pta", src)]));
        let got = claims(&backend, &linked);
        eprintln!("{name}: {got:?}");
        assert_eq!(got, oracle(&backend, &linked.core), "{name}");
        // A handler's event (`use`) comes in the host's event records.
        assert!(
            got.iter().any(|(id, _)| id == "host-events"),
            "{name}: {got:?}"
        );
    }
    // A paused call is spawned and found due through the task payloads.
    let waits = linked(build(&backend, &[("mod.pta", WAITS)]));
    let ids: Vec<String> = claims(&backend, &waits)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert!(
        ids.iter().any(|id| id.contains("task")),
        "a wait's tasks: {ids:?}"
    );
}

#[test]
fn each_claim_is_the_hash_host_json_publishes() {
    let Some(backend) = backend() else { return };
    let host: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            engine()
                .unwrap()
                .join("crates/manifold-wasm-abi/wit/host.json"),
        )
        .unwrap(),
    )
    .unwrap();
    // Every track payload host.json names has the contract's hash.
    let published = host["payloads"].as_object().expect("host.json's payloads");
    assert!(!published.is_empty());
    for (id, p) in published {
        let Some(hash) = p["hash"].as_str() else {
            continue;
        };
        assert_eq!(
            backend.bundle.schemas.payloads[id].hash.as_deref(),
            Some(hash),
            "{id}"
        );
    }
    // An envelope payload says its own version and is never claimed.
    assert_eq!(
        backend.bundle.schemas.payloads["mod-declarations"].hash,
        None
    );
    let linked = linked(build(&backend, &[("mod.pta", COUNTER)]));
    for (id, hash) in claims(&backend, &linked) {
        assert!(
            hash.starts_with("pay1:") && hash.len() == 37,
            "{id}: {hash}"
        );
        if let Some(h) = published.get(&id).and_then(|p| p["hash"].as_str()) {
            assert_eq!(h, hash, "{id}");
        }
    }
}

/// The declarations an engine before D07 reads (v15) have no `payloads`: the
/// compiler leaves them out there, and the mod is not checked.
#[test]
fn an_engine_before_payload_claims_is_told_none() {
    use patina_host::schema::TypeDef;
    let Some(engine) = engine() else { return };
    let mut bundle = patina_host::HostBundle::read_manifold_checkout(&engine).unwrap();
    let Some(TypeDef::Struct(fields)) = bundle.schemas.types.get_mut("ModDeclarations") else {
        panic!("`ModDeclarations` is a struct");
    };
    let before = fields.len();
    fields.retain(|f| f.name != "payloads");
    assert_eq!(
        fields.len(),
        before - 1,
        "this engine reads payload claims (v16)"
    );
    bundle
        .schemas
        .payloads
        .get_mut("mod-declarations")
        .unwrap()
        .envelope = Some(15);
    let backend = Arc::new(Backend::new(bundle).expect("the backend"));
    let decl = declared(&backend, &linked(build(&backend, &[("mod.pta", COUNTER)])));
    assert_eq!(decl.field("format_version"), Some(&Value::Uint(15)));
    assert!(decl.field("payloads").is_none());
}

#[test]
fn a_site_names_its_interface_and_function() {
    let Some(backend) = backend() else { return };
    let def = &backend.bundle.schemas.payloads["task-spawn"];
    let sites: Vec<(&str, &str)> = def.site_functions().collect();
    assert_eq!(sites, [("manifold:core/tasks", "start")]);
    let def = &backend.bundle.schemas.payloads["entity-op"];
    let sites: Vec<(&str, &str)> = def.site_functions().collect();
    assert!(
        sites.contains(&("manifold:entity/entity", "submit")),
        "{sites:?}"
    );
}
