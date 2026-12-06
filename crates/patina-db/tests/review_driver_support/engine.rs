//! The one rule for every test of this crate that needs Manifold's host bundle: the
//! engine is the checkout `PATINA_MANIFOLD_ENGINE` names, or the one linked at
//! `engine/`. With neither the test fails; `PATINA_SKIP_ENGINE_TESTS=1` is the one way
//! to skip it, and it says that nothing was checked. A test never passes empty.
//!
//! Included by path from the older test files and from each `review_*_support`, so
//! there is one definition.
#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::Arc;

use patina_host::HostBundle;
use patina_manifold::Backend;

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The engine checkout the tests read the host bundle from.
pub fn engine() -> Option<PathBuf> {
    let engine = std::env::var_os("PATINA_MANIFOLD_ENGINE")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("engine"));
    if engine.join("crates/manifold-wit/wit/host.json").exists() {
        return Some(engine);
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

/// The engine's content list (`docs/engine-content`), as the bundle reads it: none
/// without an engine.
pub fn engine_content() -> Vec<(String, String)> {
    engine()
        .map(|e| patina_host::read_engine_content(&e).expect("the engine's content list"))
        .unwrap_or_default()
}

/// The sockets of the base library's player model (base-humanoid's
/// `assets/base/models/player/default.model.ron`) that these tests name: `hand_r`. A
/// build learns a socket from a dependency's models, and the corpus's catalog lists
/// none; these tests build without the base checkout, so they read this stand-in of
/// the model as a build reads the model.
pub fn add_base_sockets(assets: &mut patina_sema::Assets) {
    patina_manifold::assets::add_model_sockets(
        assets,
        "assets/base/models/player/default.model.ron",
        "(sockets: { \"hand_r\": (node: \"rightItem\") })",
    );
}

pub fn backend() -> Option<Arc<Backend>> {
    let engine = engine()?;
    let bundle = HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
    Some(Arc::new(Backend::new(bundle).expect("the backend")))
}

/// The engine's backend as an engine without the contract flags `flags` would be
/// (what an older engine says).
pub fn without<S: AsRef<str>>(flags: &[S]) -> Option<Arc<Backend>> {
    let mut bundle = HostBundle::read_manifold_checkout(&engine()?).expect("the host bundle");
    for f in flags {
        bundle.description.features.remove(f.as_ref());
    }
    Some(Arc::new(Backend::new(bundle).expect("the backend")))
}

/// The engine's host bundle with `n` made-up `HostEvent` variants after its own,
/// as an engine that adds kinds of host event would have: a mod's bytes must not
/// move with them (rung 13, after engine stage 2).
pub fn with_more_host_events(n: u32) -> Option<Arc<Backend>> {
    use patina_host::schema::{Field, Payload, Prim, Ty, TypeDef, Variant};
    let mut bundle = HostBundle::read_manifold_checkout(&engine()?).expect("the host bundle");
    let Some(TypeDef::Enum(variants)) = bundle.schemas.types.get_mut("HostEvent") else {
        panic!("`HostEvent` is an enum");
    };
    let next = variants.iter().map(|v| v.index).max().unwrap_or(0) + 1;
    for i in 0..n {
        variants.push(Variant {
            name: format!("Imagined{i}"),
            index: next + i,
            payload: Payload::Struct(vec![
                Field {
                    name: "peer".into(),
                    ty: Ty::Prim(Prim::U64),
                },
                Field {
                    name: "what".into(),
                    ty: Ty::Prim(Prim::String),
                },
            ]),
        });
    }
    Some(Arc::new(Backend::new(bundle).expect("the backend")))
}
