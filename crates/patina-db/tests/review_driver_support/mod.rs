//! Shared by the `review_driver_*` tests: test mods' sources read from `tests/mods`
//! (never what a build left in their folders), built
//! against Manifold's real host bundle, in sessions that save as `patina watch` does.
//!
//! These tests need the engine's files (`PATINA_MANIFOLD_ENGINE`, or the checkout
//! linked at `engine/`). Without them they fail; `PATINA_SKIP_ENGINE_TESTS=1` is the
//! one way to skip them, and it says so.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use patina_db::{Build, Db};
use patina_host::HostBundle;
use patina_manifold::Backend;
use patina_manifold::package::ShapeLedger;
use patina_sema::{Assets, Diagnostic};
use patina_syntax::LineIndex;

pub mod sources;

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

pub fn backend() -> Option<Arc<Backend>> {
    let engine = engine()?;
    let bundle = HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
    Some(Arc::new(Backend::new(bundle).expect("the backend")))
}

pub fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The folder of `tests/mods/<name>`, and its sources under `sub/` that end in `ext`:
/// the files a fresh clone holds, never what a build left there (see `sources`).
fn files(name: &str, sub: &str, ext: &str) -> (PathBuf, Vec<PathBuf>) {
    let dir = root().join("tests/mods").join(name);
    let within = dir.join(sub);
    let files = sources::sources(&root(), &dir)
        .into_iter()
        .filter(|p| p.starts_with(&within) && p.to_string_lossy().ends_with(ext))
        .collect();
    (dir, files)
}

/// The scripts of `tests/mods/<name>`, by path in the mod.
pub fn scripts(name: &str) -> BTreeMap<String, String> {
    let (dir, files) = files(name, "scripts", ".pta");
    files
        .iter()
        .map(|p| (sources::rel(&dir, p), std::fs::read_to_string(p).unwrap()))
        .collect()
}

/// The assets the mods `names` (folders of `tests/mods`) give: their data and their
/// `assets.txt`, as the driver reads them in a folder no build has run in.
pub fn assets(names: &[&str]) -> Assets {
    let mut assets = Assets::default();
    for name in names {
        let (dir, files) = files(name, "data", ".ron");
        for p in files {
            let text = std::fs::read_to_string(&p).unwrap();
            patina_manifold::assets::add_data_file(&mut assets, &sources::rel(&dir, &p), &text);
        }
        if let Ok(text) = std::fs::read_to_string(dir.join("assets.txt")) {
            patina_manifold::assets::add_listed(&mut assets, &text);
        }
    }
    patina_manifold::assets::finish(&mut assets);
    assets
}

/// A session over one mod, as `patina watch` holds one: a database that lives across
/// saves and the shape ledger the saves write.
pub struct Session {
    pub db: Db,
    pub ledger: ShapeLedger,
    pub mod_id: String,
    files: BTreeMap<String, String>,
}

impl Session {
    pub fn new(backend: &Arc<Backend>, mod_id: &str, assets: Assets) -> Self {
        let mut db = Db::new(Arc::clone(backend));
        db.set_assets(assets);
        Session {
            db,
            ledger: ShapeLedger::default(),
            mod_id: mod_id.to_string(),
            files: BTreeMap::new(),
        }
    }

    /// Save: the mod's scripts are exactly `files` now.
    pub fn save(&mut self, files: &BTreeMap<String, String>) -> Build {
        for gone in self.files.keys().filter(|p| !files.contains_key(*p)) {
            self.db.remove_file(gone);
        }
        for (path, text) in files {
            self.db.set_file(path, text.clone());
        }
        self.files = files.clone();
        let b = self.db.build(&self.mod_id, &self.ledger);
        if b.linked.is_some() {
            self.ledger = b.ledger.clone();
        }
        b
    }

    /// A diagnostic as the CLI prints it.
    pub fn render(&self, d: &Diagnostic) -> String {
        let text = self.db.file(&d.file).unwrap_or("");
        d.render(&LineIndex::new(text))
    }

    pub fn rendered(&self, b: &Build) -> Vec<String> {
        b.diagnostics.iter().map(|d| self.render(d)).collect()
    }
}

/// `text` with the one `old` in it replaced by `new`.
pub fn replaced(text: &str, old: &str, new: &str) -> String {
    assert!(text.contains(old), "{old:?} is not in the text");
    text.replacen(old, new, 1)
}

/// `files` with `path`'s one `old` replaced by `new`.
pub fn edit(
    files: &BTreeMap<String, String>,
    path: &str,
    old: &str,
    new: &str,
) -> BTreeMap<String, String> {
    let mut out = files.clone();
    let text = out.get(path).unwrap_or_else(|| panic!("no {path}"));
    let text = replaced(text, old, new);
    out.insert(path.to_string(), text);
    out
}
