//! The files a build reads and writes, behind one small trait, so that the driver can
//! be tested without a file system and so that it can know what it read.
//!
//! - [`RealDisk`] is the file system.
//! - [`MemDisk`] is a folder tree in memory, for tests: it can refuse a read or a
//!   write on demand and remembers the order of what was written.
//! - [`Reads`] wraps a disk and records every file read and every folder listed, with
//!   when each last changed. `patina watch` compares that record with the disk: a file
//!   the build reads is watched because it was read, not because a list names it.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// When a file last changed, and how long it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub modified: u128,
    pub len: u64,
}

pub trait Disk {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    /// A folder's entries, each with whether it is a folder; none when it is missing.
    fn list(&self, dir: &Path) -> Vec<(String, bool)>;
    /// `None` when there is no such file.
    fn stamp(&self, path: &Path) -> Option<Stamp>;
    /// Write the whole file so that a reader sees the old bytes or the new, never
    /// half; its folder is made if missing.
    fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), String>;
    /// Delete the file; one already missing is no error.
    fn delete(&self, path: &Path) -> Result<(), String>;
}

/// The file system.
pub struct RealDisk;

impl Disk for RealDisk {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn list(&self, dir: &Path) -> Vec<(String, bool)> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .flatten()
            .map(|e| {
                (
                    e.file_name().to_string_lossy().into_owned(),
                    e.path().is_dir(),
                )
            })
            .collect()
    }

    fn stamp(&self, path: &Path) -> Option<Stamp> {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() {
            return None;
        }
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        Some(Stamp {
            modified,
            len: meta.len(),
        })
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        write_atomic(path, bytes)
    }

    fn delete(&self, path: &Path) -> Result<(), String> {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                Err(format!("{}: {e}", path.display()))
            }
            _ => Ok(()),
        }
    }
}

/// What a [`MemDisk`] is told to refuse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refuse {
    Read,
    Write,
}

/// A folder tree in memory. Paths are compared with `/` between their parts.
#[derive(Default)]
pub struct MemDisk {
    files: RefCell<BTreeMap<String, (Vec<u8>, u128)>>,
    clock: Cell<u128>,
    refusals: RefCell<Vec<(String, Refuse, u32)>>,
    written: RefCell<Vec<String>>,
}

fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

impl MemDisk {
    pub fn new() -> Self {
        MemDisk::default()
    }

    /// Put a file, as an editor's save would.
    pub fn put(&self, path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) {
        self.clock.set(self.clock.get() + 1);
        self.files.borrow_mut().insert(
            slashed(path.as_ref()),
            (bytes.as_ref().to_vec(), self.clock.get()),
        );
    }

    pub fn remove(&self, path: impl AsRef<Path>) {
        self.files.borrow_mut().remove(&slashed(path.as_ref()));
    }

    pub fn get(&self, path: impl AsRef<Path>) -> Option<Vec<u8>> {
        self.files
            .borrow()
            .get(&slashed(path.as_ref()))
            .map(|(b, _)| b.clone())
    }

    pub fn text(&self, path: impl AsRef<Path>) -> Option<String> {
        self.get(path)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    /// Every file, by path.
    pub fn paths(&self) -> Vec<String> {
        self.files.borrow().keys().cloned().collect()
    }

    /// Refuse the next `times` reads or writes of `path`.
    pub fn refuse(&self, path: impl AsRef<Path>, what: Refuse, times: u32) {
        self.refusals
            .borrow_mut()
            .push((slashed(path.as_ref()), what, times));
    }

    fn refused(&self, path: &str, what: Refuse) -> bool {
        let mut refusals = self.refusals.borrow_mut();
        let Some(r) = refusals
            .iter_mut()
            .find(|(p, w, left)| p == path && *w == what && *left > 0)
        else {
            return false;
        };
        r.2 -= 1;
        true
    }

    /// Refuse nothing any more.
    pub fn allow(&self) {
        self.refusals.borrow_mut().clear();
    }

    /// The files written through [`Disk::write`] since the last call, in order.
    pub fn take_written(&self) -> Vec<String> {
        std::mem::take(&mut self.written.borrow_mut())
    }
}

impl Disk for MemDisk {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let p = slashed(path);
        if self.refused(&p, Refuse::Read) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the file is in use",
            ));
        }
        self.files
            .borrow()
            .get(&p)
            .map(|(b, _)| b.clone())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such file"))
    }

    fn list(&self, dir: &Path) -> Vec<(String, bool)> {
        let prefix = format!("{}/", slashed(dir).trim_end_matches('/'));
        let mut out: Vec<(String, bool)> = Vec::new();
        for path in self.files.borrow().keys() {
            let Some(rest) = path.strip_prefix(&prefix) else {
                continue;
            };
            let (name, is_dir) = match rest.split_once('/') {
                Some((name, _)) => (name, true),
                None => (rest, false),
            };
            if !out.iter().any(|(n, _)| n == name) {
                out.push((name.to_string(), is_dir));
            }
        }
        // No order is promised: a test that depends on one would pass by luck.
        out.reverse();
        out
    }

    fn stamp(&self, path: &Path) -> Option<Stamp> {
        self.files
            .borrow()
            .get(&slashed(path))
            .map(|(b, at)| Stamp {
                modified: *at,
                len: b.len() as u64,
            })
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        let p = slashed(path);
        if self.refused(&p, Refuse::Write) {
            return Err(format!("{p}: Access is denied."));
        }
        self.put(path, bytes);
        self.written.borrow_mut().push(p);
        Ok(())
    }

    fn delete(&self, path: &Path) -> Result<(), String> {
        let p = slashed(path);
        if self.refused(&p, Refuse::Write) {
            return Err(format!("{p}: Access is denied."));
        }
        self.files.borrow_mut().remove(&p);
        Ok(())
    }
}

/// What a build saw of one path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A file it read, or looked for (`None`).
    File(Option<Stamp>),
    /// A folder it listed, entries in name order.
    Dir(Vec<(String, bool)>),
}

/// Everything a build read, by path.
pub type Record = BTreeMap<PathBuf, Mark>;

/// A file's text as a build reads it.
pub enum Text {
    Missing,
    Utf8(String),
    /// Not UTF-8: the text before the first bad byte, which is at byte `at`.
    NotUtf8 {
        valid: String,
        at: usize,
    },
}

/// A disk that records what is read through it.
pub struct Reads<'d> {
    disk: &'d dyn Disk,
    record: RefCell<Record>,
    /// Each path as [`Reads::unchanged`] looked at it: once a reading, however many
    /// records name it.
    looked: RefCell<Record>,
}

impl<'d> Reads<'d> {
    pub fn new(disk: &'d dyn Disk) -> Self {
        Reads {
            disk,
            record: RefCell::new(Record::new()),
            looked: RefCell::new(Record::new()),
        }
    }

    pub fn into_record(self) -> Record {
        self.record.into_inner()
    }

    /// Whether the disk shows every path of `record` as it was: [`look_again`], each
    /// path looked at once however many records ask (a mod's dependencies share
    /// most of what they read).
    pub fn unchanged(&self, record: &Record) -> bool {
        let mut looked = self.looked.borrow_mut();
        record.iter().all(|(path, mark)| {
            let now = looked.entry(path.clone()).or_insert_with(|| match mark {
                Mark::File(_) => Mark::File(self.disk.stamp(path)),
                Mark::Dir(_) => {
                    let mut entries = self.disk.list(path);
                    entries.sort();
                    Mark::Dir(entries)
                }
            });
            now == mark
        })
    }

    /// Take `record` as read through this too: what another reading of the disk
    /// saw (a dependency's surface, kept or made with its own reads).
    pub fn join(&self, record: &Record) {
        self.record
            .borrow_mut()
            .extend(record.iter().map(|(p, m)| (p.clone(), m.clone())));
    }

    /// A file's bytes; `Ok(None)` when it is missing. The stamp is taken before the
    /// read, so a file that changes meanwhile shows as changed afterwards.
    pub fn bytes(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        let stamp = self.disk.stamp(path);
        self.record
            .borrow_mut()
            .insert(path.to_path_buf(), Mark::File(stamp));
        if stamp.is_none() {
            return Ok(None);
        }
        match self.disk.read(path) {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn text(&self, path: &Path) -> io::Result<Text> {
        Ok(match self.bytes(path)? {
            None => Text::Missing,
            Some(bytes) => match String::from_utf8(bytes) {
                Ok(s) => Text::Utf8(s),
                Err(e) => {
                    let at = e.utf8_error().valid_up_to();
                    let mut bytes = e.into_bytes();
                    bytes.truncate(at);
                    Text::NotUtf8 {
                        valid: String::from_utf8(bytes).unwrap_or_default(),
                        at,
                    }
                }
            },
        })
    }

    /// Every file under `dir` whose name ends in `ext`, in the order of their paths
    /// from `dir` written with `/`: the same on every file system.
    pub fn walk(&self, dir: &Path, ext: &str) -> Vec<PathBuf> {
        let mut out: Vec<(String, PathBuf)> = Vec::new();
        self.walk_into(dir, "", ext, &mut out);
        out.sort();
        out.into_iter().map(|(_, p)| p).collect()
    }

    fn walk_into(&self, dir: &Path, rel: &str, ext: &str, out: &mut Vec<(String, PathBuf)>) {
        let mut entries = self.disk.list(dir);
        entries.sort();
        self.record
            .borrow_mut()
            .insert(dir.to_path_buf(), Mark::Dir(entries.clone()));
        for (name, is_dir) in entries {
            let path = dir.join(&name);
            let rel = format!("{rel}/{name}");
            if is_dir {
                self.walk_into(&path, &rel, ext, out);
            } else if name.ends_with(ext) {
                out.push((rel, path));
            }
        }
    }
}

/// `record` as the disk stands now: the same paths, looked at again.
pub fn look_again(disk: &dyn Disk, record: &Record) -> Record {
    record
        .iter()
        .map(|(path, mark)| {
            let now = match mark {
                Mark::File(_) => Mark::File(disk.stamp(path)),
                Mark::Dir(_) => {
                    let mut entries = disk.list(path);
                    entries.sort();
                    Mark::Dir(entries)
                }
            };
            (path.clone(), now)
        })
        .collect()
}

/// The temporary file `path` is written through: beside it, and this process's own,
/// so a `watch` and a `build` of one folder at once never share one.
pub fn temp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!("{name}.{}.patina-tmp", std::process::id()))
}

/// Write `bytes` to `path` through a temporary file in the same folder, renamed
/// into place. When either step fails the temporary file is removed and `path` is
/// as it was.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = temp_path(path);
    let done = std::fs::write(&tmp, bytes)
        .map_err(|e| format!("{}: {e}", tmp.display()))
        .and_then(|()| std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display())));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

#[cfg(test)]
#[path = "../tests/src/disk_test.rs"]
mod tests;
