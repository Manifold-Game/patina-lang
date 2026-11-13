//! Shared by the driver's tests: the test mods copied onto a disk in memory, and the
//! backend from Manifold's real host bundle.
//!
//! These tests need the engine's files (`PATINA_MANIFOLD_ENGINE`, or the checkout
//! linked at `engine/`). Without them they fail; `PATINA_SKIP_ENGINE_TESTS=1` is the
//! one way to skip them, and it says so.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use patina::disk::{Disk, MemDisk};
use patina::driver::{FixedHost, Session};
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

pub fn backend() -> Option<Arc<Backend>> {
    let engine = engine()?;
    let bundle = HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
    Some(Arc::new(Backend::new(bundle).expect("the backend")))
}

fn copy_into(disk: &MemDisk, from: &Path, to: &str) {
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        let dest = format!("{to}/{name}");
        if p.is_dir() {
            copy_into(disk, &p, &dest);
        } else if !name.ends_with(".wasm") && name != "contract.toml" && !name.ends_with("-tmp") {
            disk.put(&dest, std::fs::read(&p).unwrap());
        }
    }
}

/// Copy `tests/mods/<name>` to the folder `to` of `disk`, without what a build
/// writes beside it (the component and its summary).
pub fn copy_mod(disk: &MemDisk, name: &str, to: &str) {
    copy_into(disk, &root().join("tests/mods").join(name), to);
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
