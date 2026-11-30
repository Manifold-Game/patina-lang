//! A published package read as a folder (X6, dec:1424-1432; crossmod-1 P): a
//! dependency given as its `.mod` (`--with pumps.mod`) is built against as the folder
//! it was packed from.
//!
//! [`ArchiveDisk`] wraps a [`Disk`]. A path inside a file whose name ends in `.mod`
//! (`deps/pumps.mod/mod.toml`) is an entry of that zip archive, read from it; every
//! other path is the wrapped disk's. So whatever a build reads of a dependency's folder
//! reads the same from its package: its `mod.toml`, its component (which carries its
//! `pub` surface, [`patina_sema::interface::SECTION`]) and its `data/`. A package names
//! its component `mod.wasm` ([`PACKAGE_COMPONENT`]), whatever its `mod.toml` says.
//!
//! An entry's stamp is its archive's (and its own length), so `patina watch` sees a
//! package replaced as every one of its files changed. A package is never written to.
//!
//! Archives are read with the `zip` crate at the engine's pin, with the engine
//! reader's limits (`manifold-mod-archive`): at most [`MAX_ENTRIES`] entries,
//! [`MAX_ENTRY_SIZE`] bytes an entry and [`MAX_TOTAL_SIZE`] in all, and no name
//! that leaves the archive.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use crate::disk::{Disk, Stamp};

/// The name a published package gives its component (the engine's packer).
pub const PACKAGE_COMPONENT: &str = "mod.wasm";

/// The most entries a package may have (the engine reader's limit).
pub const MAX_ENTRIES: usize = 65_536;
/// The largest entry, unpacked (the engine reader's limit).
pub const MAX_ENTRY_SIZE: u64 = 256 * 1024 * 1024;
/// The most a package may unpack to (the engine reader's limit).
pub const MAX_TOTAL_SIZE: u64 = 1024 * 1024 * 1024;

/// A package's files, by their path inside it (`data/items/pump.ron`).
#[derive(Debug, Default)]
pub struct Package {
    files: BTreeMap<String, Vec<u8>>,
}

impl Package {
    /// The package in `bytes`, or why it can't be read.
    pub fn read(bytes: &[u8]) -> Result<Package, String> {
        let mut zip = zip::ZipArchive::new(io::Cursor::new(bytes))
            .map_err(|e| format!("not a package (a zip archive): {e}"))?;
        if zip.len() > MAX_ENTRIES {
            return Err(format!(
                "it has {} entries; a package has at most {MAX_ENTRIES}",
                zip.len()
            ));
        }
        let mut files = BTreeMap::new();
        let mut total = 0u64;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| format!("entry {i}: {e}"))?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_string();
            if !safe(&name) {
                return Err(format!("its entry `{name}` leaves the package"));
            }
            if entry.size() > MAX_ENTRY_SIZE {
                return Err(format!(
                    "its entry `{name}` unpacks to {} bytes; an entry has at most {MAX_ENTRY_SIZE}",
                    entry.size()
                ));
            }
            // What it says it holds is checked as it is read, never trusted.
            let mut data = Vec::new();
            (&mut entry)
                .take(MAX_ENTRY_SIZE + 1)
                .read_to_end(&mut data)
                .map_err(|e| format!("its entry `{name}`: {e}"))?;
            if data.len() as u64 > MAX_ENTRY_SIZE {
                return Err(format!(
                    "its entry `{name}` unpacks past {MAX_ENTRY_SIZE} bytes"
                ));
            }
            total += data.len() as u64;
            if total > MAX_TOTAL_SIZE {
                return Err(format!("it unpacks past {MAX_TOTAL_SIZE} bytes"));
            }
            files.insert(name, data);
        }
        Ok(Package { files })
    }

    /// The file at `rel` (`/` between its parts).
    pub fn file(&self, rel: &str) -> Option<&[u8]> {
        self.files.get(rel).map(Vec::as_slice)
    }

    /// The entries directly in the folder `rel` (the package's root when empty), each
    /// with whether it is a folder.
    pub fn list(&self, rel: &str) -> Vec<(String, bool)> {
        let prefix = if rel.is_empty() {
            String::new()
        } else {
            format!("{rel}/")
        };
        let mut out: Vec<(String, bool)> = Vec::new();
        for name in self.files.keys() {
            let Some(rest) = name.strip_prefix(&prefix) else {
                continue;
            };
            let entry = match rest.split_once('/') {
                Some((dir, _)) => (dir.to_string(), true),
                None => (rest.to_string(), false),
            };
            if !out.contains(&entry) {
                out.push(entry);
            }
        }
        out
    }
}

/// Whether an entry's name stays inside its package: relative, `/` between parts, and
/// no `..`, empty or drive part.
fn safe(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && !name.contains(':')
        && name
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..")
}

/// A package as it was read: its files, or why it can't be read.
type Loaded = Rc<Result<Package, String>>;

/// A disk on which a `.mod` file is also a folder of its entries.
pub struct ArchiveDisk {
    inner: Rc<dyn Disk>,
    /// The packages read, by path, with the stamp they were read at: a package
    /// replaced is read again.
    read: RefCell<BTreeMap<PathBuf, (Stamp, Loaded)>>,
}

impl ArchiveDisk {
    pub fn new(inner: Rc<dyn Disk>) -> Self {
        ArchiveDisk {
            inner,
            read: RefCell::new(BTreeMap::new()),
        }
    }

    /// Whether `path` is a package: a file whose name ends in `.mod`.
    fn package_at(&self, path: &Path) -> Option<Stamp> {
        let name = path.file_name()?.to_str()?;
        if !name.ends_with(".mod") {
            return None;
        }
        self.inner.stamp(path)
    }

    /// The package `path` is in and its path inside it (`/` between its parts), when
    /// it is inside one.
    fn inside(&self, path: &Path) -> Option<(PathBuf, Stamp, String)> {
        for a in path.ancestors().skip(1) {
            let Some(stamp) = self.package_at(a) else {
                continue;
            };
            let mut parts: Vec<&str> = Vec::new();
            for c in path.strip_prefix(a).ok()?.components() {
                match c {
                    Component::Normal(n) => parts.push(n.to_str()?),
                    _ => return None,
                }
            }
            return Some((a.to_path_buf(), stamp, parts.join("/")));
        }
        None
    }

    /// The package at `at`, read once for each stamp it has.
    fn package(&self, at: &Path, stamp: Stamp) -> Loaded {
        if let Some((s, p)) = self.read.borrow().get(at)
            && *s == stamp
        {
            return Rc::clone(p);
        }
        let package = match self.inner.read(at) {
            Ok(bytes) => Package::read(&bytes).map_err(|e| format!("{}: {e}", at.display())),
            Err(e) => Err(format!("{}: {e}", at.display())),
        };
        let package = Rc::new(package);
        self.read
            .borrow_mut()
            .insert(at.to_path_buf(), (stamp, Rc::clone(&package)));
        package
    }

    /// Why the package at `at` can't be read, when it can't: a build says it.
    pub fn problem(&self, at: &Path) -> Option<String> {
        let stamp = self.package_at(at)?;
        self.package(at, stamp).as_ref().as_ref().err().cloned()
    }
}

impl Disk for ArchiveDisk {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let Some((at, stamp, rel)) = self.inside(path) else {
            return self.inner.read(path);
        };
        match self.package(&at, stamp).as_ref() {
            Ok(p) => p
                .file(&rel)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound)),
            Err(e) => Err(io::Error::new(io::ErrorKind::InvalidData, e.clone())),
        }
    }

    fn list(&self, dir: &Path) -> Vec<(String, bool)> {
        if let Some(stamp) = self.package_at(dir) {
            return match self.package(dir, stamp).as_ref() {
                Ok(p) => p.list(""),
                Err(_) => Vec::new(),
            };
        }
        let Some((at, stamp, rel)) = self.inside(dir) else {
            return self.inner.list(dir);
        };
        match self.package(&at, stamp).as_ref() {
            Ok(p) => p.list(&rel),
            Err(_) => Vec::new(),
        }
    }

    fn stamp(&self, path: &Path) -> Option<Stamp> {
        let Some((at, stamp, rel)) = self.inside(path) else {
            return self.inner.stamp(path);
        };
        match self.package(&at, stamp).as_ref() {
            Ok(p) => p.file(&rel).map(|f| Stamp {
                modified: stamp.modified,
                len: f.len() as u64,
            }),
            Err(_) => None,
        }
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        if let Some((at, ..)) = self.inside(path) {
            return Err(format!(
                "{}: a published package is read, never written",
                at.display()
            ));
        }
        self.inner.write(path, bytes)
    }

    fn delete(&self, path: &Path) -> Result<(), String> {
        if let Some((at, ..)) = self.inside(path) {
            return Err(format!(
                "{}: a published package is read, never written",
                at.display()
            ));
        }
        self.inner.delete(path)
    }
}

#[cfg(test)]
#[path = "../tests/src/archive_test.rs"]
mod tests;
