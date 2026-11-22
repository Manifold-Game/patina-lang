//! Shared by the driver's tests: the test mods' sources copied onto a disk in
//! memory (never what a build left in their folders), and the backend from
//! Manifold's real host bundle.
//!
//! These tests need the engine's files (`PATINA_MANIFOLD_ENGINE`, or the checkout
//! linked at `engine/`). Without them they fail; `PATINA_SKIP_ENGINE_TESTS=1` is the
//! one way to skip them, and it says so. A test mod that depends on the base library
//! (`patina-frost`: base-logic's `Cooldown`, base-vitals' `Effects`) is built with the
//! base packs from the base checkout ([`base`]), as the e2e loads them.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use patina::disk::{Disk, MemDisk};
use patina::driver::{FixedHost, Session};
use patina_host::HostBundle;
use patina_manifold::Backend;

#[path = "../../../patina-db/tests/review_driver_support/sources.rs"]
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

/// Copy the sources of the folder `from` to the folder `to` of `disk`: every file
/// but those a `.gitignore` names, of `top` (a folder `from` is in, or `from`
/// itself) and below. What a build left in `from` is no source: see `sources`.
pub fn copy_dir(disk: &MemDisk, top: &Path, from: &Path, to: &str) {
    for p in sources::sources(top, from) {
        let dest = format!("{to}/{}", sources::rel(from, &p));
        disk.put(&dest, std::fs::read(&p).unwrap());
    }
}

/// The base library checkout the base packs come from: `PATINA_MANIFOLD_BASE`, else
/// the `base/` link at the top of this repository (as `engine/` links the engine).
/// Without one these tests fail, as without an engine.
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

/// The base packs `names` and every pack they require (their `[deps]`, not the
/// optional ones), a pack after what it needs: the `with` of a test mod that depends on
/// them.
pub fn base_with(names: &[&str]) -> Vec<String> {
    fn visit(base: &Path, name: &str, out: &mut Vec<String>) {
        if out.iter().any(|n| n == name) {
            return;
        }
        let toml = std::fs::read_to_string(base.join(name).join("mod.toml"))
            .unwrap_or_else(|e| panic!("no base pack `{name}` in {}: {e}", base.display()));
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
                visit(base, key.trim().trim_matches('"'), out);
            }
        }
        out.push(name.to_string());
    }
    let base = base();
    let mut out = Vec::new();
    for name in names {
        visit(&base, name, &mut out);
    }
    out
}

/// What `patina-frost` is built with: the stand-ins' data (its cast sound) and the
/// base packs its staff needs (base-logic's `Cooldown`, base-vitals' `Effects`,
/// base-player's slowness and swiftness) with what they require.
pub fn frost_with() -> Vec<String> {
    let mut with = vec!["base-standins".to_string()];
    with.extend(base_with(&["base-logic", "base-vitals", "base-player"]));
    with
}

/// What `patina-koth` is built with: the base packs it builds on (base-teams'
/// `Scoreboard` and `Sides`, base-logic's `Zone`) with what they require
/// (ladder-on-base 2).
pub fn koth_with() -> Vec<String> {
    base_with(&["base-teams", "base-logic"])
}

/// What `patina-grapple` is built with: the stand-ins' data (its sounds) and the
/// base packs it builds on (base-logic's `Cooldown`, base-player's `Pull` and
/// `motion.pull`) with what they require.
pub fn grapple_with() -> Vec<String> {
    let mut with = vec!["base-standins".to_string()];
    with.extend(base_with(&["base-logic", "base-player"]));
    with
}

/// Copy `tests/mods/<name>` to the folder `to` of `disk` as a fresh clone holds it:
/// without what a build writes there (the component, its summary, the data the
/// scripts declare), whether or not the checkout holds such files. A `base-` pack
/// that isn't a test mod comes from the base checkout ([`base`]), its committed
/// component and all.
pub fn copy_mod(disk: &MemDisk, name: &str, to: &str) {
    let own = root().join("tests/mods").join(name);
    if name.starts_with("base-") && !own.is_dir() {
        // A base pack commits what its build writes (its component, its contract), so
        // every file of its folder is its source.
        fn all(disk: &MemDisk, dir: &Path, to: &str) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if e.path().is_dir() {
                    all(disk, &e.path(), &format!("{to}/{name}"));
                } else {
                    disk.put(format!("{to}/{name}"), std::fs::read(e.path()).unwrap());
                }
            }
        }
        all(disk, &base().join(name), to);
        return;
    }
    copy_dir(disk, &root(), &own, to);
}

/// A disk with `name` at `mod/` and each of `with` at `with/<name>/`, and a session
/// over it.
pub fn open(backend: &Arc<Backend>, name: &str, with: &[&str]) -> (Rc<MemDisk>, Session) {
    let disk = Rc::new(MemDisk::new());
    copy_mod(&disk, name, "mod");
    let mut withs = Vec::new();
    for w in with {
        copy_mod(&disk, w, &format!("with/{w}"));
        withs.push(PathBuf::from(format!("with/{w}")));
    }
    let session = session(&disk, backend, &withs);
    (disk, session)
}

pub fn session(disk: &Rc<MemDisk>, backend: &Arc<Backend>, with: &[PathBuf]) -> Session {
    session_on(disk, &Rc::new(FixedHost::new(Arc::clone(backend))), with)
}

/// A session whose host the test keeps a hand on.
pub fn session_on(disk: &Rc<MemDisk>, host: &Rc<FixedHost>, with: &[PathBuf]) -> Session {
    let shared: Rc<dyn Disk> = Rc::clone(disk) as Rc<dyn Disk>;
    let mut s =
        Session::open(shared, Rc::clone(host) as _, Path::new("mod"), with).expect("the mod opens");
    // Every reused result is computed again and compared (P0991 when stale).
    s.db.set_verify(true);
    s
}

/// The folders `open` puts the `with` mods in.
pub fn withs(with: &[&str]) -> Vec<PathBuf> {
    with.iter()
        .map(|w| PathBuf::from(format!("with/{w}")))
        .collect()
}

/// Every file of the disk with its bytes.
pub fn snapshot(disk: &MemDisk) -> BTreeMap<String, Vec<u8>> {
    disk.paths()
        .into_iter()
        .map(|p| {
            let bytes = disk.get(&p).unwrap();
            (p, bytes)
        })
        .collect()
}

/// Replace the one `old` in the file at `path` with `new`, as a save.
pub fn edit(disk: &MemDisk, path: &str, old: &str, new: &str) {
    let text = disk.text(path).unwrap_or_else(|| panic!("no {path}"));
    assert!(text.contains(old), "{old:?} is not in {path}");
    disk.put(path, text.replacen(old, new, 1));
}

/// Each part's newest version in a ledger's text.
/// The persist version the component at `component` declares for `part`, and
/// whether it is a draft (D09): read from the shape it carries (format 2).
pub fn declared(disk: &MemDisk, component: &str, part: &str) -> (u16, bool) {
    let bytes = disk.get(component).expect("a component");
    let shape =
        patina_db::ReloadShape::from_component(&bytes).expect("the component carries its shape");
    let p = &shape.parts[part];
    (p.version.expect("format 2 gives a version"), p.draft)
}

pub fn versions(ledger: &str) -> BTreeMap<String, u16> {
    let mut out = BTreeMap::new();
    for l in ledger.lines().filter(|l| !l.starts_with('#')) {
        let mut it = l.split(' ');
        if let (Some(p), Some(Ok(v))) = (it.next(), it.next().map(str::parse::<u16>)) {
            let e = out.entry(p.to_string()).or_insert(v);
            *e = (*e).max(v);
        }
    }
    out
}
