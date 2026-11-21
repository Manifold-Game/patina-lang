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
    if engine
        .join("crates/manifold-wasm-abi/wit/host.json")
        .exists()
    {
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

/// The base library checkout: `PATINA_MANIFOLD_BASE`, else the `base/` link at the top
/// of this repository, as the ladder and the end-to-end tests find it [K10a].
pub fn base() -> PathBuf {
    let dir = std::env::var_os("PATINA_MANIFOLD_BASE")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("base"));
    assert!(
        dir.join("base-logic/mod.toml").is_file(),
        "no base library at {}: link a manifold-base checkout there (`ln -s <checkout> base` \
         at the top of this repository) or set PATINA_MANIFOLD_BASE",
        dir.display()
    );
    dir
}

/// Add the sockets of the base library's models (`<pack>/assets/**/*.model.ron`), as a
/// mod that depends on the pack learns them: `@base:hand_r` is base-humanoid's, and the
/// examples' catalog no longer lists it as a stand-in [K6; base-lib-3].
pub fn add_base_sockets(assets: &mut patina_sema::Assets) {
    fn models(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                models(&p, out);
            } else if p.to_string_lossy().ends_with(".model.ron") {
                out.push(p);
            }
        }
    }
    let base = base();
    let mut packs: Vec<PathBuf> = std::fs::read_dir(&base)
        .expect("the base library")
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("base-"))
        })
        .collect();
    packs.sort();
    for pack in packs {
        let mut found = Vec::new();
        models(&pack.join("assets"), &mut found);
        for p in found {
            let text = std::fs::read_to_string(&p).expect("a model file");
            let rel = p
                .strip_prefix(&pack)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            patina_manifold::assets::add_model_sockets(assets, &rel, &text);
        }
    }
}

pub fn backend() -> Option<Arc<Backend>> {
    let engine = engine()?;
    let bundle = HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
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
