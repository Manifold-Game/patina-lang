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
use patina_manifold::Backend;
use patina_manifold::package::ShapeLedger;
use patina_sema::{Assets, Diagnostic};
use patina_syntax::LineIndex;

pub mod sources;

mod engine;
#[allow(unused_imports)]
pub use engine::{backend, engine, root, with_more_host_events, without};

pub fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The base library checkout: `PATINA_MANIFOLD_BASE`, else the `base/` link at the
/// top of this repository.
pub fn base() -> PathBuf {
    let dir = std::env::var_os("PATINA_MANIFOLD_BASE")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("base"));
    assert!(
        dir.join("base-logic/mod.toml").is_file(),
        "no base library at {}: link a manifold-base checkout there (`ln -s <checkout> base`) \
         or set PATINA_MANIFOLD_BASE",
        dir.display()
    );
    dir
}

/// The folder of `tests/mods/<name>` (a `base-` pack that isn't a test mod: the base
/// checkout's), and its sources under `sub/` that end in `ext`: the files a fresh clone
/// holds, never what a build left there (see `sources`).
fn files(name: &str, sub: &str, ext: &str) -> (PathBuf, Vec<PathBuf>) {
    let own = root().join("tests/mods").join(name);
    let (dir, all) = if name.starts_with("base-") && !own.is_dir() {
        // A base pack commits what its build writes, so every file of its folder is
        // its source.
        fn walk(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                if e.path().is_dir() {
                    walk(&e.path(), out);
                } else {
                    out.push(e.path());
                }
            }
        }
        let dir = base().join(name);
        let mut all = Vec::new();
        walk(&dir, &mut all);
        all.sort();
        (dir, all)
    } else {
        let all = sources::sources(&root(), &own);
        (own, all)
    };
    let within = dir.join(sub);
    let files = all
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

/// The ids a `mod.toml` requires under `[deps]` (not the optional ones).
fn required_deps(toml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_deps = false;
    for line in toml.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_deps = line == "[deps]";
            continue;
        }
        if let Some((key, value)) = line.split_once('=').filter(|_| in_deps)
            && !(value.contains("optional") && value.contains("true"))
        {
            out.push(key.trim().trim_matches('"').to_string());
        }
    }
    out
}

/// The base packs `names` and every pack they require, a pack after what it needs.
pub fn base_closure(names: &[String]) -> Vec<String> {
    fn visit(name: &str, out: &mut Vec<String>) {
        if out.iter().any(|n| n == name) {
            return;
        }
        let toml = std::fs::read_to_string(base().join(name).join("mod.toml"))
            .unwrap_or_else(|e| panic!("no base pack `{name}`: {e}"));
        for dep in required_deps(&toml) {
            visit(&dep, out);
        }
        out.push(name.to_string());
    }
    let mut out = Vec::new();
    for name in names {
        visit(name, &mut out);
    }
    out
}

/// The `pub` surfaces of the base packs `names` that have code: each its committed
/// `.patina/interface.pta`, keyed in the namespace its `mod.toml` names.
pub fn base_interfaces(names: &[String]) -> Vec<patina_sema::Interface> {
    names
        .iter()
        .filter_map(|name| {
            let dir = base().join(name);
            let text = std::fs::read_to_string(dir.join(".patina/interface.pta")).ok()?;
            let toml = std::fs::read_to_string(dir.join("mod.toml")).unwrap();
            let namespace = toml.lines().find_map(|l| {
                l.trim()
                    .strip_prefix("namespace")
                    .and_then(|r| r.trim().strip_prefix('='))
                    .map(|v| v.trim().trim_matches('"').to_string())
            });
            Some(patina_sema::Interface {
                module: name.clone(),
                text,
                namespace,
            })
        })
        .collect()
}

/// A session over the test mod `name` as its `mod.toml` has it: test-patina's data and
/// its own, and for each base pack it depends on (with what that needs) the pack's
/// data and its `pub` surface (ladder-on-base).
pub fn session_of(backend: &Arc<Backend>, name: &str) -> Session {
    let toml =
        std::fs::read_to_string(root().join("tests/mods").join(name).join("mod.toml")).unwrap();
    let base: Vec<String> = required_deps(&toml)
        .into_iter()
        .filter(|d| d.starts_with("base-") && !root().join("tests/mods").join(d).is_dir())
        .collect();
    let base = base_closure(&base);
    let mut names: Vec<&str> = vec![name, "test-patina"];
    names.extend(base.iter().map(String::as_str));
    let mut s = Session::new(backend, name, assets(&names));
    s.db.set_interfaces(base_interfaces(&base));
    s
}

/// A session over one mod, as `patina watch` holds one: a database that lives across
/// saves, and the shape ledger, which only a publish writes (D09).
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
        self.db.build(&self.mod_id, &self.ledger)
    }

    /// Publish: build `files` as a release, and the ledger records it (D09).
    pub fn publish(&mut self, files: &BTreeMap<String, String>) -> Build {
        self.db.set_release(true);
        let b = self.save(files);
        self.db.set_release(false);
        if b.linked.is_some() {
            self.ledger = b.ledger.clone();
        }
        b
    }

    /// A diagnostic as the CLI prints it.
    pub fn render(&self, d: &Diagnostic) -> String {
        let text = self.db.file(&d.file).unwrap_or("");
        d.render_with(&LineIndex::new(text), &|f| {
            self.db.file(f).map(str::to_string)
        })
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
