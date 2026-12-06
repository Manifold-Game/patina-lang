//! Shared by the wasm build's tests: the engine the host bundle comes from (the one
//! rule every test that needs it keeps: `PATINA_MANIFOLD_ENGINE`, else `engine/`;
//! `PATINA_SKIP_ENGINE_TESTS=1` skips, saying so) and a small mod to build.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use patina_web::Request;

#[path = "../../../patina-db/tests/review_driver_support/engine.rs"]
mod engine_rule;
pub use engine_rule::engine;

pub const MOD_TOML: &str =
    "[package]\nid = \"web-probe\"\nversion = \"0.1.0\"\n\n[runtime]\nmemory = \"scratch\"\n";

/// A mod with state, a function, a handler and a message: enough of the language to
/// go through every stage and the link.
pub const MAIN: &str = "pub component Counter {
    sync var clicks = 0
    let step = 2

    pub fn total() -> int => clicks

    on use(by: Player) {
        clicks += step
        by.tell(\"Clicked {clicks} times.\")
    }
}
";

/// The request for [`MAIN`] against the engine's host bundle.
pub fn request(engine: &std::path::Path) -> Request {
    let mut files: BTreeMap<String, String> =
        patina_web::sdk_files(engine, "sdk").expect("the engine's host bundle files");
    files.insert("mod/mod.toml".into(), MOD_TOML.into());
    files.insert("mod/scripts/main.pta".into(), MAIN.into());
    Request {
        sdk: "sdk".into(),
        module: "mod".into(),
        with: Vec::new(),
        ship: false,
        files,
    }
}

/// Where cargo builds: the target folder this test was built in.
pub fn target_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .expect("the target folder")
        .to_path_buf()
}
