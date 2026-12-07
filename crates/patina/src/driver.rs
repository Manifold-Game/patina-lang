//! Building a mod folder: what `patina build`, `check` and `watch` do, as a library
//! the tests call. The command line (`main.rs`) parses arguments, prints what a build
//! says and sleeps between polls; everything else is here.
//!
//! A [`Session`] is one mod folder being built, once or again and again: it holds the
//! incremental database across builds. Every file goes through a [`Disk`], and every
//! build reads all of its inputs through a recorder ([`Reads`]): `mod.toml`, the
//! scripts and screens, the data and `assets.txt` of the mod and of each `--with`
//! mod, and the shape ledger. A [`Watcher`] rebuilds when what the last build read
//! is no longer what the disk holds, so an input cannot be read and not watched.
//! The host bundle is read by its own crate, so its files are stamped apart
//! ([`Host::stamp`]).

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use patina_backend::{HostBackend, Linked, ShapeLedger};
use patina_db::{Analysis, Db, ReloadShape, Stats};
use patina_host::HostBundle;
// bridge(stage 8): a mod folder is read as Manifold lays it out (its data, brains,
// blocks, screens and models; `mod.toml`'s `uses` and `[[extends]]`) and its backend
// is made from an engine checkout. The command line picks its host already
// (`patina_cli::main_with`, `crate::host::ManifoldHost`); the session, its disk and
// its watch move to `patina-cli` at the cut, over what a host reads of its folders.
use patina_manifold::{Backend, ManifoldLinked};
use patina_sema::Diagnostic;
use patina_syntax::LineIndex;

use crate::disk::{Disk, Mark, Reads, Record, Text, look_again};
use crate::publish::{self, Packer};

/// The stack the command line runs the compiler on, in bytes: the stack every host
/// gives it (`patina_syntax::COMPILER_STACK`, `specs/compiler-depth.md`). Code nested as
/// deep as the language allows (`patina_syntax::MAX_NESTING`) needs at most a quarter
/// of it in any one stage, in a debug build (`crates/patina-depth`);
/// `tests/review_driver_depth.rs` runs the whole on it.
///
/// It is named here, not left to the platform: a main thread has 1 MiB on Windows
/// and 8 MiB on Linux, and a build must not pass on one and overflow on the other.
/// (It was 1 MiB until 2026-11-21, decided call K: the checker needed 1.5 MiB on
/// nested races at the limit by then.)
pub const BUILD_STACK: usize = patina_syntax::COMPILER_STACK;

/// A mod folder, as its `mod.toml` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModFolder {
    pub dir: PathBuf,
    pub id: String,
    /// The component's file name (`[package] wasm`).
    pub wasm: String,
}

/// The first line of the block of `mod.toml` the driver keeps: the extension points
/// the mod's code extends [E1; rung 16].
pub const EXTENDS_BEGIN: &str =
    "# patina: the points this mod's code extends (`patina build` writes this block)";
/// The block's last line.
pub const EXTENDS_END: &str = "# patina: end of the points this mod's code extends";

/// `mod.toml`'s text with the driver's block of `[[extends]]` as `extends` (each a
/// point and the versions it implements) says: the block a build wrote before is
/// dropped, and one is written at the end for each point the author's own
/// `[[extends]]` doesn't name. A point the author names is theirs, as written.
pub fn with_extends(text: &str, extends: &[patina_manifold::brushes::Extends]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end();
        if bare == EXTENDS_BEGIN {
            inside = true;
        } else if inside {
            inside = bare != EXTENDS_END;
        } else {
            out.push_str(line);
        }
    }
    let authored = |point: &str| {
        out.lines().any(|l| {
            l.split_once('=').is_some_and(|(k, v)| {
                k.trim() == "point"
                    && v.split('#').next().unwrap_or("").trim().trim_matches('"') == point
            })
        })
    };
    let ours: Vec<&patina_manifold::brushes::Extends> =
        extends.iter().filter(|e| !authored(&e.point)).collect();
    if ours.is_empty() {
        return out;
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !out.is_empty() && !out.ends_with("\n\n") {
        out.push('\n');
    }
    out.push_str(EXTENDS_BEGIN);
    out.push('\n');
    for e in ours {
        out.push_str(&format!(
            "[[extends]]\npoint = \"{}\"\nversion = \"{}\"\n",
            e.point, e.version
        ));
        if let Some(f) = e.fuel {
            out.push_str(&format!(
                "fuel = {{ base = {}, per_row = {} }}\n",
                f.base, f.per_row
            ));
        }
    }
    out.push_str(EXTENDS_END);
    out.push('\n');
    out
}

/// `[package]`'s `id` and `wasm` from a `mod.toml`'s text.
pub fn package_of_mod_toml(text: &str) -> (Option<String>, Option<String>) {
    let mut section = String::new();
    let (mut id, mut wasm) = (None, None);
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line.trim_matches(['[', ']']).to_string();
            continue;
        }
        if section != "package" {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            // The value is the quoted text: a `#` after it starts a comment.
            let v = v.trim();
            let v = match v.strip_prefix('"').and_then(|rest| rest.split_once('"')) {
                Some((quoted, _)) => quoted.to_string(),
                None => v.split('#').next().unwrap_or("").trim().to_string(),
            };
            match k.trim() {
                "id" => id = Some(v),
                "wasm" => wasm = Some(v),
                _ => {}
            }
        }
    }
    (id, wasm)
}

/// `[package]`'s `namespace` from a `mod.toml`'s text: the namespace the mod
/// declares its keys in, when it is not the mod's id.
pub fn namespace_of_mod_toml(text: &str) -> Option<String> {
    let mut section = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line.trim_matches(['[', ']']).to_string();
            continue;
        }
        if section != "package" {
            continue;
        }
        if let Some((k, v)) = line.split_once('=')
            && k.trim() == "namespace"
        {
            let v = v.trim();
            return Some(
                match v.strip_prefix('"').and_then(|rest| rest.split_once('"')) {
                    Some((quoted, _)) => quoted.to_string(),
                    None => v.split('#').next().unwrap_or("").trim().to_string(),
                },
            );
        }
    }
    None
}

/// The `pub` surface the component in `dir` carries, when it carries one
/// ([`patina_sema::interface::SECTION`]) [X6; crossmod-1 P].
fn carried_surface(
    reads: &Reads<'_>,
    dir: &Path,
    toml: &str,
    id: &str,
) -> Option<patina_sema::Interface> {
    // A contract mod's package: its surface as a file [crossmod-1 K].
    if let Ok(Some(data)) = reads.bytes(&dir.join(CONTRACT_SURFACE))
        && let Some(surface) = patina_sema::Interface::from_section(id, &data)
    {
        return Some(surface);
    }
    let wasm = package_of_mod_toml(toml)
        .1
        .unwrap_or_else(|| format!("{}.component.wasm", id.replace('-', "_")));
    // A published package names its component `mod.wasm`, whatever `mod.toml` says.
    let bytes = match reads.bytes(&dir.join(&wasm)).ok()? {
        Some(b) => b,
        None => reads
            .bytes(&dir.join(crate::archive::PACKAGE_COMPONENT))
            .ok()??,
    };
    let data = patina_wasm::sections::custom_section(&bytes, patina_sema::interface::SECTION)?;
    patina_sema::Interface::from_section(id, &data)
}

/// Where a contract mod's package holds its `pub` surface, beside its `mod.toml`
/// ([`patina_sema::Interface::to_section`]'s form) [X2; crossmod-1 K, the engine's E3].
pub const CONTRACT_SURFACE: &str = "interface.pta";

/// `[package]`'s `version` from a `mod.toml`'s text, when it names one.
pub fn version_of_mod_toml(text: &str) -> Option<String> {
    package_value(text, "version")
}

/// `[package]`'s `kind` from a `mod.toml`'s text (`game-module`, `contract`), when it
/// names one.
pub fn kind_of_mod_toml(text: &str) -> Option<String> {
    package_value(text, "kind")
}

/// The value of `[package]`'s `key` in a `mod.toml`'s text: the quoted text, or the
/// bare word before a comment.
fn package_value(text: &str, key: &str) -> Option<String> {
    let mut section = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line.trim_matches(['[', ']']).to_string();
            continue;
        }
        if section != "package" {
            continue;
        }
        if let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            let v = v.trim();
            return Some(
                match v.strip_prefix('"').and_then(|rest| rest.split_once('"')) {
                    Some((quoted, _)) => quoted.to_string(),
                    None => v.split('#').next().unwrap_or("").trim().to_string(),
                },
            );
        }
    }
    None
}

/// `[deps]` of a `mod.toml`'s text: each dependency's id, and whether it is
/// `optional = true`. An entry is `id = "^0.1"`, `id = { version = "^0.1", optional
/// = true }`, or a table of its own (`[deps.id]`).
pub fn deps_of_mod_toml(text: &str) -> Vec<(String, bool)> {
    let unquoted = |s: &str| s.trim().trim_matches('"').to_string();
    let says_optional = |s: &str| {
        s.split_once("optional")
            .and_then(|(_, rest)| rest.trim_start().strip_prefix('='))
            .is_some_and(|v| v.trim_start().starts_with("true"))
    };
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut section = String::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            section = line.trim_matches(['[', ']']).trim().to_string();
            if let Some(id) = section.strip_prefix("deps.") {
                out.push((unquoted(id), false));
            }
            continue;
        }
        if section == "deps" {
            if let Some((id, value)) = line.split_once('=') {
                out.push((unquoted(id), says_optional(value)));
            }
        } else if section.starts_with("deps.")
            && says_optional(line)
            && let Some(last) = out.last_mut()
        {
            last.1 = true;
        }
    }
    out
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

fn read_error(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// A path as a message names it: with `/`, on every system.
fn shown(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Whether a component carries persist versions a release recorded in the ledger
/// (D09): a part at a released version, or a draft past 1, which a release had the
/// version before. A component from before it carried its shape (format 1, or none)
/// is from before D09, when every build was recorded. A component whose parts are
/// all drafts of 1, or that has none, knows no release: a build without the ledger
/// declares it again.
fn carries_release(component: &[u8]) -> bool {
    match ReloadShape::from_component(component) {
        Some(shape) => shape
            .parts
            .values()
            .any(|p| !p.draft || p.version.is_some_and(|v| v > 1)),
        None => true,
    }
}

/// The moment a build starts, to say how long it took: none in the compiler's wasm
/// build (`crates/patina-web`), whose platform has no clock (`Instant::now` panics
/// there), so its summary says 0 ms.
fn clock() -> Option<Instant> {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        None
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        Some(Instant::now())
    }
}

/// Where the host bundle comes from, and whether it changed.
pub trait Host {
    /// A number that changes when the bundle's files do.
    fn stamp(&self) -> u64;
    /// Read the bundle and make its backend.
    fn backend(&self) -> Result<Arc<dyn HostBackend>, String>;
}

/// A Manifold checkout: the bundle is its contract's files and its content list
/// (`HostBundle::read_manifold_checkout`).
pub struct EngineCheckout(pub PathBuf);

impl EngineCheckout {
    fn stamp_into(dir: &Path, h: &mut DefaultHasher) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            if p.is_dir() {
                Self::stamp_into(&p, h);
            } else if let Ok(meta) = std::fs::metadata(&p) {
                p.hash(h);
                meta.len().hash(h);
                meta.modified().ok().hash(h);
            }
        }
    }
}

impl Host for EngineCheckout {
    fn stamp(&self) -> u64 {
        let mut h = DefaultHasher::new();
        Self::stamp_into(&self.0.join("crates/manifold-wit/wit"), &mut h);
        Self::stamp_into(&self.0.join(patina_host::ENGINE_CONTENT_DIR), &mut h);
        let signatures = self.0.join("crates/manifold-contract/signatures.txt");
        if let Ok(meta) = std::fs::metadata(&signatures) {
            meta.len().hash(&mut h);
            meta.modified().ok().hash(&mut h);
        }
        h.finish()
    }

    fn backend(&self) -> Result<Arc<dyn HostBackend>, String> {
        let bundle = HostBundle::read_manifold_checkout(&self.0)?;
        Ok(Arc::new(Backend::new(bundle)?))
    }
}

/// A backend already made, for tests: [`FixedHost::touch`] stands for a change of
/// the bundle's files.
pub struct FixedHost {
    backend: Arc<dyn HostBackend>,
    version: Cell<u64>,
    reads: Cell<u32>,
}

impl FixedHost {
    pub fn new(backend: Arc<dyn HostBackend>) -> Self {
        FixedHost {
            backend,
            version: Cell::new(0),
            reads: Cell::new(0),
        }
    }

    pub fn touch(&self) {
        self.version.set(self.version.get() + 1);
    }

    /// How often the bundle was read.
    pub fn reads(&self) -> u32 {
        self.reads.get()
    }
}

impl Host for FixedHost {
    fn stamp(&self) -> u64 {
        self.version.get()
    }

    fn backend(&self) -> Result<Arc<dyn HostBackend>, String> {
        self.reads.set(self.reads.get() + 1);
        Ok(Arc::clone(&self.backend))
    }
}

/// What one build did.
pub struct Outcome {
    /// It compiled, and was written when the build writes.
    pub built: bool,
    /// The build's diagnostics.
    pub raw: Vec<Diagnostic>,
    /// The same as the command line prints them.
    pub diagnostics: Vec<String>,
    /// What the driver itself has to say, a line each.
    pub notes: Vec<String>,
    /// The line that sums the build up.
    pub summary: String,
    /// The lowered functions as text, when asked for.
    pub pir: Option<String>,
    /// The component a build that compiles gives.
    pub component: Option<Vec<u8>>,
    pub stats: Stats,
    /// What an editor's front-end check knew of the mod ([`Session::check_for_editor`]).
    pub analysis: Option<Arc<Analysis>>,
}

/// Which check an editor asks for ([`Session::check_for_editor`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorCheck {
    /// The front end alone, on every edit: no lowering, link or reload check. The
    /// outcome carries what the check knew ([`Outcome::analysis`]).
    Front,
    /// What `patina check` does, on a save: everything but the write.
    Full,
}

/// What `patina publish` did.
pub struct Publication {
    /// The build, to ship.
    pub build: Outcome,
    /// What the engine's packer said, a line each.
    pub packer: Vec<String>,
    /// The archive the packer wrote, when it wrote one.
    pub archive: Option<PathBuf>,
    /// The line that sums it up.
    pub summary: String,
}

impl Outcome {
    pub fn errors(&self) -> usize {
        self.raw.iter().filter(|d| d.is_error()).count()
    }

    pub fn codes(&self) -> Vec<&'static str> {
        self.raw.iter().map(|d| d.code).collect()
    }
}

/// One mod folder being built.
pub struct Session {
    disk: Rc<dyn Disk>,
    host: Rc<dyn Host>,
    host_stamp: u64,
    with: Vec<PathBuf>,
    pub m: ModFolder,
    /// The mods `mod.toml` lists under `[deps]`, by id: the ones whose assets its
    /// scripts may name.
    pub deps: BTreeSet<String>,
    /// A contract mod (`kind = "contract"`): it builds no component [X2].
    pub contract: bool,
    pub db: Db,
    /// The scripts and screens the database holds, by path in the mod.
    held: BTreeSet<String>,
    /// What the last build read.
    record: Record,
    /// Write the component as it is shipped, without its names
    /// (`patina build --ship`).
    pub ship: bool,
    /// Ship without the `manifold.debug` section too: no file names or lines in the
    /// release (`patina publish --strip-debug`, dec:1790-1791).
    pub strip_debug: bool,
    /// Each `--with` dependency, opened as a mod of its own and kept: its surface
    /// says which of its functions compute only, which needs it checked [H3, X4].
    dep_sessions: BTreeMap<PathBuf, Session>,
    /// As a dependency: the surface last given a dependent, with everything read to
    /// make it. While the disk shows every path as it was, the surface is the same,
    /// and a dependent's build takes it without checking the mod again.
    kept_surface: Option<(Record, patina_sema::Interface)>,
    /// What each folder given with `--with` gave the mod's assets, with everything
    /// read to make it, by folder and the id it is a stranger as (none for a
    /// dependency): while the disk shows all of it as it was, a save reads none of it
    /// again.
    kept_dirs: BTreeMap<(PathBuf, Option<String>), (Record, DirAssets)>,
    /// The check an editor asked for, while it runs ([`Session::check_for_editor`]).
    editor: Option<EditorCheck>,
    /// The folder's component as the running shape was last read from it, for an
    /// editor's checks: read again when it changes on disk.
    running_stamp: Option<Option<crate::disk::Stamp>>,
    /// The ledger with the last linked build's drafts recorded: what a publish of
    /// that build writes (D09).
    recorded: Option<ShapeLedger>,
    /// The mod's public data keys, `(kind, key)`, each with the keys it was released
    /// under (its data's `was`): what its own data and assets declare in its
    /// namespace, which a release's interface lists for grading [X6].
    public_keys: BTreeMap<(String, String), Vec<String>>,
}

/// What one folder gives a mod's assets ([`Session::dir_assets`]).
#[derive(Clone)]
struct DirAssets {
    notes: Vec<String>,
    assets: patina_sema::Assets,
    known: BTreeSet<(String, String)>,
    theirs: BTreeMap<(String, String), String>,
    own_data: BTreeMap<String, String>,
    /// The mod's own public data keys, each with the keys it was released under (its
    /// own folder only) [X6].
    public_keys: Option<BTreeMap<(String, String), Vec<String>>>,
}

impl Session {
    /// Manifold's backend, for what the session still reads of a mod folder as
    /// Manifold lays it out (its data files and brains, its release track).
    // bridge(stage 8): a host's mod folder layout comes from its `HostFactory`
    // when the session moves to `patina-cli`; until then the session is Manifold's.
    fn manifold(&self) -> &Backend {
        Backend::of(&*self.db.backend).expect("the command line builds Manifold mods")
    }

    /// Open the mod folder `dir`; `with` are the mods whose assets it may name. A
    /// `with` entry may be a dependency's published package (`pumps.mod`), read as the
    /// folder it was packed from ([`crate::archive`]).
    pub fn open(
        disk: Rc<dyn Disk>,
        host: Rc<dyn Host>,
        dir: &Path,
        with: &[PathBuf],
    ) -> Result<Self, String> {
        let archives = crate::archive::ArchiveDisk::new(disk);
        // A package that can't be read is said at once, not left as a dependency
        // that declares nothing.
        for w in with {
            if let Some(why) = archives.problem(w) {
                return Err(format!("--with {}: {why}", w.display()));
            }
        }
        let disk: Rc<dyn Disk> = Rc::new(archives);
        let backend = host.backend()?;
        Self::open_with(disk, host, dir, with, backend)
    }

    /// [`Session::open`], with the backend already made: a dependency's session
    /// shares its dependent's.
    fn open_with(
        disk: Rc<dyn Disk>,
        host: Rc<dyn Host>,
        dir: &Path,
        with: &[PathBuf],
        backend: Arc<dyn HostBackend>,
    ) -> Result<Self, String> {
        let host_stamp = host.stamp();
        let db = Db::new(backend);
        let mut s = Session {
            disk,
            host,
            host_stamp,
            with: with.to_vec(),
            m: ModFolder {
                dir: dir.to_path_buf(),
                id: String::new(),
                wasm: String::new(),
            },
            deps: BTreeSet::new(),
            contract: false,
            db,
            held: BTreeSet::new(),
            record: Record::new(),
            ship: false,
            strip_debug: false,
            dep_sessions: BTreeMap::new(),
            kept_surface: None,
            kept_dirs: BTreeMap::new(),
            editor: None,
            running_stamp: None,
            recorded: None,
            public_keys: BTreeMap::new(),
        };
        // A folder that is no mod is said at once, not at the first build.
        let disk = Rc::clone(&s.disk);
        s.read_mod(&Reads::new(&*disk))?;
        Ok(s)
    }

    pub fn ledger_path(&self) -> PathBuf {
        self.m.dir.join(".patina/shapes.txt")
    }

    /// The last release's `pub` surface, which the next is graded against [X6]:
    /// `.patina/interface.pta`, its first line the version it was released as.
    pub fn interface_path(&self) -> PathBuf {
        self.m.dir.join(".patina/interface.pta")
    }

    pub fn component_path(&self) -> PathBuf {
        self.m.dir.join(&self.m.wasm)
    }

    /// Whether the host bundle's files are not the ones the backend was made from.
    pub fn host_changed(&self) -> bool {
        self.host.stamp() != self.host_stamp
    }

    /// What the last build read.
    pub fn record(&self) -> &Record {
        &self.record
    }

    /// What the last build read, as the disk holds it now.
    pub fn look(&self) -> Record {
        look_again(&*self.disk, &self.record)
    }

    /// `mod.toml`: the mod's id, its component's name and the permissions it uses.
    fn read_mod(&mut self, reads: &Reads<'_>) -> Result<(), String> {
        let path = self.m.dir.join("mod.toml");
        let text = match reads.text(&path).map_err(|e| read_error(&path, e))? {
            Text::Utf8(t) => t,
            Text::Missing => return Err(format!("{}: no such file", path.display())),
            Text::NotUtf8 { .. } => return Err(format!("{}: not UTF-8 text", path.display())),
        };
        let (id, wasm) = package_of_mod_toml(&text);
        let id = id.ok_or_else(|| format!("{}: no [package] id", path.display()))?;
        self.m.wasm = wasm.unwrap_or_else(|| format!("{}.component.wasm", id.replace('-', "_")));
        self.m.id = id;
        let deps = deps_of_mod_toml(&text);
        // Which are `optional = true`: their names exist only inside `if mod` [X5].
        self.db.set_optional_deps(
            deps.iter()
                .filter(|(_, optional)| *optional)
                .map(|(id, _)| id.clone())
                .collect(),
        );
        self.deps = deps.into_iter().map(|(id, _)| id).collect();
        // A contract mod: traits, enums and structs, and no component [X2].
        self.contract = kind_of_mod_toml(&text).as_deref() == Some("contract");
        self.db.set_contract(self.contract);
        self.db
            .set_uses(patina_manifold::package::uses_of_mod_toml(&text));
        // What a permission's quick fix edits (P0445).
        self.db.set_manifest(Some(text.clone()));
        self.db.set_namespace(namespace_of_mod_toml(&text));
        Ok(())
    }

    /// The id of the mod in `dir` (a `--with` folder), when it is not one this mod
    /// lists under `[deps]`: a stranger, whose assets the build sees and the
    /// scripts may not name. A folder with no `mod.toml` or no id is no mod, and
    /// nothing is said of it.
    fn stranger(&self, reads: &Reads<'_>, dir: &Path) -> Option<String> {
        let Ok(Text::Utf8(text)) = reads.text(&dir.join("mod.toml")) else {
            return None;
        };
        let id = package_of_mod_toml(&text).0?;
        (id != self.m.id && !self.deps.contains(&id)).then_some(id)
    }

    /// The assets the mod can name: its own data's and `assets.txt`'s, and those of
    /// the mods given with `--with`.
    ///
    /// The data files are read in the order of their paths, the same on every file
    /// system. Returns what there is to say of a file that could not be used.
    /// What folder `dir` (the mod's own when `k` is 0) gives the mod's assets: its
    /// data's keys, its block definitions, screens, models' sockets, particle
    /// effects and hand-listed assets, and for the mod's own its public keys;
    /// `stranger` is the id of a mod it does not depend on.
    fn dir_assets(
        &self,
        reads: &Reads<'_>,
        k: usize,
        dir: &Path,
        stranger: &Option<String>,
    ) -> DirAssets {
        let mut notes = Vec::new();
        let mut assets = patina_sema::Assets::default();
        let mut known: BTreeSet<(String, String)> = BTreeSet::new();
        let mut theirs: BTreeMap<(String, String), String> = BTreeMap::new();
        let mut own_data: BTreeMap<String, String> = BTreeMap::new();
        for p in reads.walk(&dir.join("data"), ".ron") {
            let text = match reads.text(&p) {
                Ok(Text::Utf8(text)) => text,
                Ok(Text::Missing) => continue,
                Ok(Text::NotUtf8 { .. }) => {
                    notes.push(format!(
                        "patina: warning: {} is not UTF-8 text: the assets it declares are not known to the scripts",
                        shown(&p)
                    ));
                    continue;
                }
                Err(e) => {
                    notes.push(format!(
                        "patina: warning: {}: {e}: the assets it declares are not known to the scripts",
                        shown(&p)
                    ));
                    continue;
                }
            };
            let in_mod = rel(dir, &p);
            if k == 0
                && let Some(under) = in_mod.strip_prefix("data/")
            {
                own_data.insert(under.to_string(), text.clone());
            }
            let mut file = patina_sema::Assets::default();
            patina_manifold::assets::add_data_file(&mut file, &in_mod, &text);
            // Brains, state trees and memory kinds [H2, H6]: the mod's own brains
            // and trees are what its hooks are checked against; any mod's memory
            // kinds type `brain.recall`.
            if patina_manifold::brain_defs::is_brain_file(&in_mod) {
                let mut data =
                    patina_manifold::brain_defs::read(&in_mod, &text, &self.manifold().slots);
                if k != 0 {
                    data.brains.clear();
                    data.trees.clear();
                }
                file.add_brain_data(data);
            }
            for (key, kind) in file.iter() {
                let entry = (key.to_string(), kind.to_string());
                match &stranger {
                    Some(id) => {
                        theirs.entry(entry).or_insert_with(|| id.clone());
                    }
                    None => {
                        known.insert(entry);
                    }
                }
            }
            assets.extend(&file);
        }
        // Its block definitions [B2]: the files its `data/declarations/blocks.ron`
        // lists under `assets/`, as the engine reads them. The mod's own type its
        // `block` scripts; another mod's are blocks its scripts name, as any
        // other asset its data declares (a brush's `@base:stone`) [rung 16].
        if let Ok(Text::Utf8(list)) =
            reads.text(&dir.join("data").join("declarations").join("blocks.ron"))
        {
            let files = patina_manifold::block_defs::declared(&list);
            // A list that names no file isn't said silently: its blocks would have
            // no definitions (independent audit, 2026-12-05, finding 18).
            let empty = list
                .chars()
                .all(|c| c.is_whitespace() || c == '[' || c == ']');
            if k == 0 && files.is_empty() && !empty {
                notes.push(format!(
                    "patina: warning: {} names no file: it is a list of paths under `assets/` (`[\"blocks/lantern.block.ron\"]`)",
                    shown(&dir.join("data/declarations/blocks.ron"))
                ));
            }
            for file in files {
                let p = dir.join(&file);
                match reads.text(&p) {
                    Ok(Text::Utf8(text)) => {
                        let Some(def) = patina_manifold::block_defs::read(&file, &text)
                        else {
                            if k == 0 {
                                notes.push(format!(
                                    "patina: warning: {} has no `name:` at its top: its block's script has no definition",
                                    shown(&p)
                                ));
                            }
                            continue;
                        };
                        if k == 0 {
                            assets.add_block(def);
                            continue;
                        }
                        let entry = (def.key.clone(), "block".to_string());
                        match &stranger {
                            Some(id) => {
                                theirs.entry(entry).or_insert_with(|| id.clone());
                            }
                            None => {
                                known.insert(entry);
                            }
                        }
                        // Its properties, for a block read as its type [B6;
                        // blocks-1].
                        assets.add_other_block(def);
                    }
                    Ok(Text::Missing) if k == 0 => notes.push(format!(
                        "patina: warning: {} lists {file}, which is not there: its block's script has no definition",
                        shown(&dir.join("data/declarations/blocks.ron"))
                    )),
                    Ok(Text::NotUtf8 { .. }) | Err(_) if k == 0 => notes.push(format!(
                        "patina: warning: {} could not be read: its block's script has no definition",
                        shown(&p)
                    )),
                    _ => {}
                }
            }
        }
        // Its screens, `@<namespace>:<stem>` of `assets/ui/screens/<stem>.ui.ron`
        // (its `mod.toml`'s namespace, else its id: the engine's key, E17;
        // base-lib-4), and what each is about [C5; items-screens-1].
        let screens = reads.walk(&dir.join("assets").join("ui").join("screens"), ".ui.ron");
        if !screens.is_empty() {
            let owner = match reads.text(&dir.join("mod.toml")) {
                Ok(Text::Utf8(text)) => {
                    namespace_of_mod_toml(&text).or_else(|| package_of_mod_toml(&text).0)
                }
                _ if k == 0 => Some(self.m.id.clone()),
                _ => None,
            };
            for p in screens.iter().filter(|_| owner.is_some()) {
                let Ok(Text::Utf8(text)) = reads.text(p) else {
                    continue;
                };
                let name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_suffix(".ui.ron"))
                    .unwrap_or_default();
                let mut file = patina_sema::Assets::default();
                patina_manifold::assets::add_screen_file(
                    &mut file,
                    owner.as_deref().unwrap_or_default(),
                    name,
                    &text,
                );
                for (key, kind) in file.iter() {
                    let entry = (key.to_string(), kind.to_string());
                    match &stranger {
                        Some(id) => {
                            theirs.entry(entry).or_insert_with(|| id.clone());
                        }
                        None => {
                            known.insert(entry);
                        }
                    }
                }
                assets.extend(&file);
            }
        }
        // Its models' sockets, in the namespace their folder names
        // (`assets/base/models/…`'s `hand_r` is `base:hand_r`): what
        // `entity.socket(@base:hand_r)` names [K6; base-lib-3].
        for p in reads.walk(&dir.join("assets"), ".model.ron") {
            let Ok(Text::Utf8(text)) = reads.text(&p) else {
                continue;
            };
            let mut file = patina_sema::Assets::default();
            patina_manifold::assets::add_model_sockets(&mut file, &rel(dir, &p), &text);
            // And the hit regions its `body_regions` names (`mymod:tail`) [P5].
            patina_manifold::assets::add_hit_regions(&mut file, &text);
            for (key, kind) in file.iter() {
                let entry = (key.to_string(), kind.to_string());
                match &stranger {
                    Some(id) => {
                        theirs.entry(entry).or_insert_with(|| id.clone());
                    }
                    None => {
                        known.insert(entry);
                    }
                }
            }
            assets.extend(&file);
        }
        // Its skeleton profiles' hit regions (`base:head`): what `Hit.region` and a
        // hit heard on `Vitals` are [P5; the owner's decision 6, 2026-12-04].
        for p in reads.walk(&dir.join("assets"), ".ron") {
            if !rel(dir, &p).contains("/skeleton_profiles/") {
                continue;
            }
            let Ok(Text::Utf8(text)) = reads.text(&p) else {
                continue;
            };
            let mut file = patina_sema::Assets::default();
            patina_manifold::assets::add_hit_regions(&mut file, &text);
            for (key, kind) in file.iter() {
                let entry = (key.to_string(), kind.to_string());
                match &stranger {
                    Some(id) => {
                        theirs.entry(entry).or_insert_with(|| id.clone());
                    }
                    None => {
                        known.insert(entry);
                    }
                }
            }
            assets.extend(&file);
        }
        // Its particle effects under `assets/particles/`, by the keys their files
        // give them: what client code plays (an effect elsewhere is listed in
        // `assets.txt`) [items-screens-1].
        for p in reads.walk(&dir.join("assets").join("particles"), ".spawner.ron") {
            let Ok(Text::Utf8(text)) = reads.text(&p) else {
                continue;
            };
            let mut file = patina_sema::Assets::default();
            patina_manifold::assets::add_particles_file(&mut file, &text);
            for (key, kind) in file.iter() {
                let entry = (key.to_string(), kind.to_string());
                match &stranger {
                    Some(id) => {
                        theirs.entry(entry).or_insert_with(|| id.clone());
                    }
                    None => {
                        known.insert(entry);
                    }
                }
            }
            assets.extend(&file);
        }
        // The mod's own public data keys: what its data and assets declare in
        // its namespace, not what it lists by hand [X6].
        let public_keys = (k == 0).then(|| {
            let ns = self.db.namespace().unwrap_or(&self.m.id).to_string();
            let mut keys: BTreeMap<(String, String), Vec<String>> = assets
                .iter()
                .filter(|(key, kind)| patina_manifold::assets::is_public_key(kind, key, &ns))
                .map(|(key, kind)| ((kind.to_string(), key.to_string()), Vec::new()))
                .collect();
            for (kind, old, key) in assets.renames() {
                if let Some(was) = keys.get_mut(&(kind.to_string(), key.to_string())) {
                    was.push(old.to_string());
                }
            }
            keys
        });
        // What is listed by hand has no declaring mod, and is not checked.
        if let Ok(Text::Utf8(text)) = reads.text(&dir.join("assets.txt")) {
            let mut listed = patina_sema::Assets::default();
            patina_manifold::assets::add_listed(&mut listed, &text);
            known.extend(
                listed
                    .iter()
                    .map(|(k, kind)| (k.to_string(), kind.to_string())),
            );
            assets.extend(&listed);
        }
        DirAssets {
            notes,
            assets,
            known,
            theirs,
            own_data,
            public_keys,
        }
    }

    fn read_assets(&mut self, reads: &Reads<'_>) -> Vec<String> {
        let mut notes = Vec::new();
        let mut assets = patina_sema::Assets::default();
        // What the mod's own data or a dependency's declares, and what only a
        // mod it does not depend on does (with that mod's id).
        let mut known: BTreeSet<(String, String)> = BTreeSet::new();
        let mut theirs: BTreeMap<(String, String), String> = BTreeMap::new();
        // The mod's own data files, by path under `data/`: the files of the kinds
        // its scripts declare are checked against them [Q2].
        let mut own_data: BTreeMap<String, String> = BTreeMap::new();
        let dirs: Vec<PathBuf> = std::iter::once(&self.m.dir)
            .chain(&self.with)
            .cloned()
            .collect();
        for (k, dir) in dirs.iter().enumerate() {
            let stranger = if k == 0 {
                None
            } else {
                self.stranger(reads, dir)
            };
            let got = if k == 0 {
                self.dir_assets(reads, k, dir, &stranger)
            } else {
                let key = (dir.clone(), stranger.clone());
                match self.kept_dirs.get(&key) {
                    Some((record, kept)) if reads.unchanged(record) => {
                        reads.join(record);
                        kept.clone()
                    }
                    _ => {
                        let disk = Rc::clone(&self.disk);
                        let own = Reads::new(&*disk);
                        let got = self.dir_assets(&own, k, dir, &stranger);
                        let record = own.into_record();
                        reads.join(&record);
                        self.kept_dirs.insert(key, (record, got.clone()));
                        got
                    }
                }
            };
            if let Some(keys) = got.public_keys {
                self.public_keys = keys;
            }
            notes.extend(got.notes);
            known.extend(got.known);
            for (entry, id) in got.theirs {
                theirs.entry(entry).or_insert(id);
            }
            assets.extend(&got.assets);
            own_data.extend(got.own_data);
        }
        // What the engine ships that a mod may name with no data of its own: its
        // blocks, from its content list [rung 16].
        let mut engine = patina_sema::Assets::default();
        patina_manifold::assets::add_engine(&mut engine, &self.db.backend.bundle().engine_content);
        known.extend(
            engine
                .iter()
                .map(|(k, kind)| (k.to_string(), kind.to_string())),
        );
        assets.extend(&engine);
        for ((key, kind), id) in &theirs {
            if !known.contains(&(key.clone(), kind.clone())) {
                assets.set_stranger(kind, key, id);
            }
        }
        patina_manifold::assets::finish(&mut assets);
        self.db.set_assets(assets);
        self.db.replace_data(own_data);
        notes
    }

    /// What the mod sees of the mods it depends on: each one's `pub` surface [X1,
    /// X6], and nothing else of it. A dependency whose folder was given with
    /// `--with` has the surface its scripts declare (the same value its own build
    /// would give a dependent, [`patina_db::Db::interface`]): it is opened as a mod
    /// of its own, with the other `--with` folders, and checked, since which of
    /// its functions compute only is part of its surface [H3, X4]. One that was
    /// not given, or has no scripts, declares nothing, but is still a mod this
    /// one knows. A `--with` folder that is not under `[deps]` gives nothing: a
    /// mod you don't depend on is unknown to the build.
    ///
    /// Everything of a dependency is read through `reads`, so a save of its
    /// script, data or `mod.toml` is a change to this mod's build, as a save of
    /// its own is.
    fn read_interfaces(&mut self, reads: &Reads<'_>) {
        let mut surfaces: BTreeMap<String, patina_sema::Interface> = self
            .deps
            .iter()
            .map(|id| (id.clone(), patina_sema::Interface::empty(id)))
            .collect();
        for dir in &self.with {
            let Ok(Text::Utf8(toml)) = reads.text(&dir.join("mod.toml")) else {
                continue;
            };
            let Some(id) = package_of_mod_toml(&toml).0 else {
                continue;
            };
            if id == self.m.id || !self.deps.contains(&id) {
                continue;
            }
            // A built dependency with no scripts: its surface is the one its
            // component carries [X6; crossmod-1 P]. A folder with neither (a data
            // pack) is read as before, its namespace with it [K1].
            if reads.walk(&dir.join("scripts"), ".pta").is_empty()
                && let Some(surface) = carried_surface(reads, dir, &toml, &id)
            {
                surfaces.insert(id.clone(), surface);
                continue;
            }
            // The dependency, checked as a mod of its own; it sees the other
            // folders given, but never itself or this mod, so a loop of
            // dependencies ends.
            let with: Vec<PathBuf> = self.with.iter().filter(|w| *w != dir).cloned().collect();
            if !self.dep_sessions.contains_key(dir) {
                let opened = Session::open_with(
                    Rc::clone(&self.disk),
                    Rc::clone(&self.host),
                    dir,
                    &with,
                    Arc::clone(&self.db.backend),
                );
                if let Ok(s) = opened {
                    self.dep_sessions.insert(dir.clone(), s);
                }
            }
            if let Some(dep) = self.dep_sessions.get_mut(dir)
                && let Ok(surface) = dep.surface(reads)
            {
                surfaces.insert(id.clone(), surface);
                continue;
            }
            // In the order of their paths, the same on every file system.
            let mut scripts: Vec<(String, String, patina_syntax::Parse)> = Vec::new();
            for p in reads.walk(&dir.join("scripts"), ".pta") {
                if let Ok(Text::Utf8(text)) = reads.text(&p) {
                    let parse = patina_syntax::parse_file(&text);
                    scripts.push((rel(dir, &p), text, parse));
                }
            }
            let files: Vec<(&str, &str, &patina_syntax::SyntaxNode)> = scripts
                .iter()
                .map(|(path, text, parse)| (path.as_str(), text.as_str(), &parse.tree))
                .collect();
            // Its namespace too, as its own session would give it [K1].
            let namespace = reads
                .text(&dir.join("mod.toml"))
                .ok()
                .and_then(|t| match t {
                    Text::Utf8(t) => namespace_of_mod_toml(&t),
                    _ => None,
                });
            surfaces.insert(
                id.clone(),
                patina_sema::Interface::of(
                    &id,
                    self.db.host_words(),
                    &files,
                    &BTreeSet::new(),
                    &BTreeSet::new(),
                )
                .in_namespace(namespace.as_deref()),
            );
        }
        self.db.set_interfaces(surfaces.into_values().collect());
    }

    /// The mod's `pub` surface, as a dependent sees it: its folder read as a build
    /// reads it, then checked [H3, X4]. What it read joins `reads`, so the
    /// dependent's watch sees a change to it. Kept while nothing it read changed:
    /// a dependent's save, which changes none of a dependency's files, checks no
    /// dependency again (each did, nested, on every save: 46 ms of the questbook's
    /// 68 on the base library; rung 18).
    fn surface(&mut self, reads: &Reads<'_>) -> Result<patina_sema::Interface, String> {
        if let Some((record, kept)) = &self.kept_surface
            && reads.unchanged(record)
        {
            reads.join(record);
            return Ok(kept.clone());
        }
        self.kept_surface = None;
        let disk = Rc::clone(&self.disk);
        let own = Reads::new(&*disk);
        self.read_mod(&own)?;
        self.read_assets(&own);
        self.read_interfaces(&own);
        self.read_sources(&own)?;
        let surface = self.db.interface(&self.m.id);
        let record = own.into_record();
        reads.join(&record);
        self.kept_surface = Some((record, surface.clone()));
        Ok(surface)
    }

    /// The mod's scripts and screens, as the folder has them now. Returns an error
    /// for each that is not UTF-8 text, at its first bad byte, with the diagnostic
    /// as the command line prints it (the file's text is not the database's).
    fn read_sources(&mut self, reads: &Reads<'_>) -> Result<Vec<(Diagnostic, String)>, String> {
        let mut files = reads.walk(&self.m.dir.join("scripts"), ".pta");
        files.extend(reads.walk(&self.m.dir.join("assets/ui"), ".ui.ron"));
        let mut now = BTreeSet::new();
        let mut bad = Vec::new();
        for p in files {
            let r = rel(&self.m.dir, &p);
            let text = match reads.text(&p).map_err(|e| read_error(&p, e))? {
                Text::Utf8(t) => t,
                // It went away between the listing and the read.
                Text::Missing => continue,
                Text::NotUtf8 { valid, at } => {
                    let d = Diagnostic::error(
                        "P0100",
                        patina_syntax::TextRange::new(at as u32, at as u32),
                        format!("`{r}` is not UTF-8 text: the byte here is no part of a character"),
                    )
                    .help("save the file as UTF-8")
                    .in_file(&r);
                    let rendered = d.render(&LineIndex::new(&valid));
                    bad.push((d, rendered));
                    continue;
                }
            };
            if r.ends_with(".pta") {
                self.db.set_file(&r, text);
            } else {
                self.db.set_screen(&r, text);
            }
            now.insert(r);
        }
        // Files that went away leave the build.
        for gone in self.held.difference(&now) {
            self.db.remove_file(gone);
        }
        self.held = now;
        Ok(bad)
    }

    fn render(&self, d: &Diagnostic) -> String {
        let text = self
            .db
            .file(&d.file)
            .or_else(|| self.db.screen(&d.file))
            .unwrap_or("");
        d.render_with(&LineIndex::new(text), &|f| {
            self.db
                .file(f)
                .or_else(|| self.db.screen(f))
                .map(str::to_string)
        })
    }

    /// Write `bytes` to `path` unless the file already holds them: a build that
    /// changes nothing touches nothing, so neither this watch nor the engine's sees
    /// a change that is none.
    fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        if self.disk.read(path).is_ok_and(|have| have == bytes) {
            return Ok(());
        }
        self.disk.write(path, bytes)
    }

    /// Build once. With `write`, a build that compiles writes the package: the data
    /// the scripts declare, the contract summary, then the component. A build that
    /// does not compile writes nothing, so a running game keeps the last code that
    /// compiled. No build writes the shape ledger: a publish does (D09).
    ///
    /// Every input is read again, each time: `mod.toml`, the assets, the scripts and
    /// screens, the ledger, and the host bundle when its files changed.
    pub fn build(&mut self, write: bool, emit_pir: bool) -> Result<Outcome, String> {
        let disk = Rc::clone(&self.disk);
        let reads = Reads::new(&*disk);
        let result = self.build_reading(&reads, write, emit_pir);
        // A build that could not read or write is no answer to the save: what was
        // read stays what the last finished build read, so the save is still new.
        if result.is_ok() {
            self.record = reads.into_record();
            if write {
                // The ledger and the component as this build wrote them are what
                // the next one would read of them.
                for written in [
                    self.ledger_path(),
                    self.component_path(),
                    self.m.dir.join("mod.toml"),
                ] {
                    if self.record.contains_key(&written) {
                        let now = Mark::File(disk.stamp(&written));
                        self.record.insert(written, now);
                    }
                }
            }
        }
        result
    }

    /// Build a provider in a development session with the dependents the session
    /// has, each opened with this mod's folder among its `--with` [X6; Q40]. The
    /// provider is checked, then each dependent against what it has now: one that no
    /// longer compiles refuses the edit, its errors at its own call sites, and
    /// nothing is written, so the game keeps the last provider and dependents that
    /// compiled. Otherwise the provider is written, then each dependent: one whose
    /// component comes out the same is not touched ([`Session::write`]), so an edit
    /// that changes nothing a dependent uses swaps the provider in alone, and one
    /// that does swaps it with the dependents it changed, which the engine takes
    /// together.
    pub fn build_with_dependents(&mut self, dependents: &mut [Session]) -> Result<Outcome, String> {
        if dependents.is_empty() {
            return self.build(true, false);
        }
        let mut out = self.check_for_editor(EditorCheck::Full)?;
        if !out.built {
            return Ok(out);
        }
        let mut broken = Vec::new();
        for d in dependents.iter_mut() {
            let checked = d.check_for_editor(EditorCheck::Full)?;
            if !checked.built {
                out.notes.push(format!(
                    "patina: {} uses {} and no longer compiles against it ({} error(s), at its call sites below)",
                    d.m.id,
                    self.m.id,
                    checked.errors()
                ));
                out.raw.extend(checked.raw);
                out.diagnostics.extend(checked.diagnostics);
                broken.push(d.m.id.clone());
            }
        }
        if !broken.is_empty() {
            out.built = false;
            out.component = None;
            out.summary = format!(
                "patina: this {} breaks {}, which use it; nothing written, so the game keeps the last {} and its dependents that compiled",
                self.m.id,
                broken.join(", "),
                self.m.id
            );
            return Ok(out);
        }
        let mut out = self.build(true, false)?;
        for d in dependents.iter_mut() {
            let before = d.disk.read(&d.component_path()).ok();
            let built = d.build(true, false)?;
            let after = d.disk.read(&d.component_path()).ok();
            if before != after {
                out.notes.push(format!(
                    "patina: {} built again against it, to swap in with it: {}",
                    d.m.id, built.summary
                ));
            }
        }
        Ok(out)
    }

    /// Check the mod as an editor does, writing nothing: the front end on every edit,
    /// or what `patina check` does on a save ([`EditorCheck`]). The disk is read as
    /// [`Session::build`] reads it, so a disk that lays the editor's open buffers
    /// over the files checks what saving them would build.
    ///
    /// The reload check compares with what the game runs, which is the folder's
    /// component: read again whenever the component changes (a `patina watch`
    /// beside the editor wrote one), and never moved by the editor's own checks.
    pub fn check_for_editor(&mut self, check: EditorCheck) -> Result<Outcome, String> {
        let stamp = self.disk.stamp(&self.component_path());
        if self.running_stamp != Some(stamp) {
            self.db.set_running(None);
            self.running_stamp = Some(stamp);
        }
        self.db.set_keep_analysis(check == EditorCheck::Front);
        self.editor = Some(check);
        let out = self.build(false, false);
        self.editor = None;
        out
    }

    /// Write the package of a build that compiled: the data the scripts declare,
    /// the contract summary, the points `mod.toml` says the code extends
    /// ([`with_extends`]), then the component. In that order the engine's watch
    /// (which follows the component) never reads a component whose summary or
    /// manifest is not there yet. The shape ledger is a publish's to write (D09).
    fn write_package(
        &self,
        linked: &Linked,
        surface: Option<&patina_sema::Interface>,
    ) -> Result<(), String> {
        // Data the scripts declare (`pub amount Coins` is an amount kind).
        for (rel, text) in &linked.data_files {
            self.write(&self.m.dir.join(rel), text.as_bytes())?;
        }
        // bridge(stage 8): the contract summary and `[[extends]]` are Manifold's
        // package; a host's own files come from its `HostFactory` at the cut.
        self.write(
            &self.m.dir.join("contract.toml"),
            linked.manifold().contract_toml.as_bytes(),
        )?;
        let manifest = self.m.dir.join("mod.toml");
        let text = self
            .disk
            .read(&manifest)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .ok_or_else(|| format!("{}: could not be read again", manifest.display()))?;
        self.write(
            &manifest,
            with_extends(&text, &linked.manifold().extends).as_bytes(),
        )?;
        self.write(&self.component_path(), &self.packaged(linked, surface)?)
    }

    /// The component as this session writes it: as built, or without its names
    /// when it is to be shipped; with the mod's `pub` surface, when it has one
    /// ([`patina_sema::interface::SECTION`]).
    fn packaged(
        &self,
        linked: &Linked,
        surface: Option<&patina_sema::Interface>,
    ) -> Result<Vec<u8>, String> {
        let component = if self.ship {
            patina_wasm::ship::shipped(
                &linked.component,
                self.strip_debug.then_some(self.db.backend.debug_section()),
            )
            .map_err(|e| format!("the built component could not be read back: {e}"))?
        } else {
            linked.component.clone()
        };
        Ok(match surface {
            Some(s) => patina_wasm::sections::with_custom_section(
                component,
                patina_sema::interface::SECTION,
                &s.to_section(),
            ),
            None => component,
        })
    }

    /// The delivery archive `patina publish` gives: `<id>.mod` beside `mod.toml`, where
    /// the engine's packer writes it.
    pub fn archive_path(&self) -> PathBuf {
        self.m.dir.join(format!("{}.mod", self.m.id))
    }

    /// Build to ship and have the engine's packer pack it ([`crate::publish`]).
    ///
    /// The packer is asked its SDK first: one of another SDK than the host bundle's
    /// packs for another engine, and is refused before anything is built, as is one
    /// that can't be run. The build is `build --ship`'s, written to the folder as that
    /// writes it; one that does not compile is handed to no packer. A packer that
    /// refuses leaves no archive of this build (a `.mod` an earlier publish wrote stays
    /// as it was), and its lines say why. The packer is handed the session's `--with`
    /// folders, the mods it was built with, for its parity gate's stage.
    ///
    /// The publish is the release (D09): its build declares no drafts, and once the
    /// packer has written the archive the shape ledger records each draft as the
    /// release's row. A ledger that can't be written takes the archive with it, so no
    /// shipped component carries a version the ledger lacks. A ledger that is missing
    /// where a release's versions are known (the folder's component or archive
    /// carries them) is refused before anything is built (Q9).
    pub fn publish(&mut self, packer: &dyn Packer) -> Result<Publication, String> {
        let disk = Rc::clone(&self.disk);
        self.read_mod(&Reads::new(&*disk))?;
        let version = &self.db.backend.bundle().description.contract_version;
        let want = publish::track_of(version).ok_or_else(|| {
            format!("the host bundle's contract version {version} names no SDK track")
        })?;
        let has = packer.sdk().map_err(|e| {
            format!(
                "publishing needs the engine's packer, cargo-mod, for SDK {want}, and {}. Install the cargo-mod of the engine the mod is built against, or name one with --cargo-mod <path>",
                // Its own words may end a sentence already.
                e.trim_end().trim_end_matches('.')
            )
        })?;
        if has != want {
            return Err(format!(
                "{} packs for SDK {has}, but the host bundle is SDK {want}: install the cargo-mod of the engine the mod is built against, or name one with --cargo-mod <path>",
                packer.name()
            ));
        }
        // A contract mod: no code, packed as a data pack is (the engine's E3).
        if self.contract {
            return self.publish_contract(packer);
        }
        self.released_without_ledger()?;
        let ship = std::mem::replace(&mut self.ship, true);
        self.db.set_release(true);
        let build = self.build(true, false);
        self.db.set_release(false);
        self.ship = ship;
        let build = build?;
        let id = self.m.id.clone();
        if !build.built {
            return Ok(Publication {
                summary: format!("patina: {id} does not compile; nothing published"),
                build,
                packer: Vec::new(),
                archive: None,
            });
        }
        // The interface graded against the last release's: a version that
        // understates the change is refused [X6; crossmod-1].
        let surface = self.db.published_interface(&id);
        let graded_text = self.graded_interface(&surface.text);
        let released = self.mod_version();
        if let Some((last, text)) = self.last_interface()
            && let Some(version) = &released
        {
            let graded = patina_sema::grade::grade(&text, &graded_text, self.db.host_words());
            if let Some(why) = patina_sema::grade::understated(&last, version, &graded) {
                return Ok(Publication {
                    summary: format!(
                        "patina: {id} {version} after {last}: {why}; nothing published"
                    ),
                    build,
                    packer: Vec::new(),
                    archive: None,
                });
            }
        }
        let archive = self.archive_path();
        let before = self.disk.stamp(&archive);
        let manifest = self.m.dir.join("mod.toml");
        // The mods it was built with are the ones its parity gate loads beside it.
        let deps = self.with.clone();
        let (summary, lines, archive) = match packer.publish(
            &manifest,
            &self.component_path(),
            &deps,
        ) {
            Err(lines) => (
                format!("patina: the engine's packer refused {id}; nothing published"),
                lines,
                None,
            ),
            Ok(lines) => match self.disk.stamp(&archive) {
                Some(after) if Some(after) != before => (
                    format!(
                        "patina: published {id} -> {} ({} KiB)",
                        shown(&archive),
                        after.len.div_ceil(1024)
                    ),
                    lines,
                    Some(archive),
                ),
                _ => (
                    format!(
                        "patina: the engine's packer said it published {id}, but did not write {}; nothing published",
                        shown(&archive)
                    ),
                    lines,
                    None,
                ),
            },
        };
        // The release's rows, written once its archive is (D09).
        let (summary, archive) = match archive {
            Some(archive) => match self
                .record_release()
                .and_then(|()| self.record_interface(&graded_text, released.as_deref()))
            {
                Ok(()) => (summary, Some(archive)),
                Err(e) => {
                    let gone = match self.disk.delete(&archive) {
                        Ok(()) => format!("{} was removed", shown(&archive)),
                        Err(why) => format!(
                            "{} could not be removed ({why}): delete it",
                            shown(&archive)
                        ),
                    };
                    (
                        format!(
                            "patina: the shape ledger could not be written ({e}), so {gone}; nothing published"
                        ),
                        None,
                    )
                }
            },
            None => (summary, None),
        };
        Ok(Publication {
            build,
            packer: lines,
            archive,
            summary,
        })
    }

    /// [`Session::publish`] of a contract mod (`kind = "contract"`) [X2; crossmod-1
    /// K]: it builds (its checks, and its surface written into the package), its
    /// interface is graded against the last release's [X6], and the packer packs it
    /// as a mod without code (the engine's E3). No component, no ledger.
    fn publish_contract(&mut self, packer: &dyn Packer) -> Result<Publication, String> {
        let build = self.build(true, false)?;
        let id = self.m.id.clone();
        if build.errors() > 0 {
            return Ok(Publication {
                summary: format!("patina: {id} does not compile; nothing published"),
                build,
                packer: Vec::new(),
                archive: None,
            });
        }
        let surface = self.db.published_interface(&id);
        let graded_text = self.graded_interface(&surface.text);
        let released = self.mod_version();
        if let Some((last, text)) = self.last_interface()
            && let Some(version) = &released
        {
            let graded = patina_sema::grade::grade(&text, &graded_text, self.db.host_words());
            if let Some(why) = patina_sema::grade::understated(&last, version, &graded) {
                return Ok(Publication {
                    summary: format!(
                        "patina: {id} {version} after {last}: {why}; nothing published"
                    ),
                    build,
                    packer: Vec::new(),
                    archive: None,
                });
            }
        }
        let archive = self.archive_path();
        let before = self.disk.stamp(&archive);
        let manifest = self.m.dir.join("mod.toml");
        let (summary, lines, archive) = match packer.pack_contract(&manifest) {
            Err(lines) => (
                format!("patina: the engine's packer refused {id}; nothing published"),
                lines,
                None,
            ),
            Ok(lines) => match self.disk.stamp(&archive) {
                Some(after) if Some(after) != before => (
                    format!(
                        "patina: published the contract {id} -> {} ({} KiB)",
                        shown(&archive),
                        after.len.div_ceil(1024)
                    ),
                    lines,
                    Some(archive),
                ),
                _ => (
                    format!(
                        "patina: the engine's packer said it packed {id}, but did not write {}; nothing published",
                        shown(&archive)
                    ),
                    lines,
                    None,
                ),
            },
        };
        if archive.is_some() {
            self.record_interface(&graded_text, released.as_deref())?;
        }
        Ok(Publication {
            build,
            packer: lines,
            archive,
            summary,
        })
    }

    /// The mod's version, as its `mod.toml` names it.
    fn mod_version(&self) -> Option<String> {
        let text = self.disk.read(&self.m.dir.join("mod.toml")).ok()?;
        version_of_mod_toml(&String::from_utf8(text).ok()?)
    }

    /// The last release's version and surface, from [`Session::interface_path`].
    fn last_interface(&self) -> Option<(String, String)> {
        let text = String::from_utf8(self.disk.read(&self.interface_path()).ok()?).ok()?;
        let (first, rest) = text.split_once('\n')?;
        let version = first.strip_prefix("// version ")?.trim().to_string();
        Some((version, rest.to_string()))
    }

    /// What a release's interface is graded as: its `pub` surface, then its public
    /// data keys, one comment line each [X6].
    fn graded_interface(&self, surface: &str) -> String {
        format!(
            "{surface}{}",
            patina_sema::grade::data_keys_block(
                self.public_keys.iter().map(|((kind, key), was)| (
                    kind.as_str(),
                    key.as_str(),
                    was.as_slice()
                ))
            )
        )
    }

    /// Write the released surface, what the next release is graded against [X6].
    fn record_interface(&self, surface: &str, version: Option<&str>) -> Result<(), String> {
        let Some(version) = version else {
            return Ok(());
        };
        self.write(
            &self.interface_path(),
            format!("// version {version}\n{surface}").as_bytes(),
        )
    }

    /// Write the ledger with the published build's drafts recorded (D09).
    fn record_release(&self) -> Result<(), String> {
        let recorded = self
            .recorded
            .as_ref()
            .ok_or("the published build left no ledger to record (a compiler bug)")?;
        self.write(&self.ledger_path(), recorded.text().as_bytes())
    }

    /// Refuse a publish whose shape ledger is missing when the folder's component
    /// or archive carries released persist versions (Q9): the ledger was their only
    /// record, and a publish would number the parts again from 1. A component whose
    /// parts are all drafts of 1, or that has none, knows no release; a draft past 1
    /// had a release before it (`carries_release`).
    fn released_without_ledger(&self) -> Result<(), String> {
        let ledger = self.ledger_path();
        if self.disk.stamp(&ledger).is_some() {
            return Ok(());
        }
        let archive = self.archive_path();
        let component = self.component_path();
        let carries = if self.disk.stamp(&archive).is_some() {
            Some(archive)
        } else {
            match self.disk.read(&component) {
                Ok(bytes) => carries_release(&bytes).then_some(component),
                Err(_) => None,
            }
        };
        match carries {
            Some(file) => Err(format!(
                "{} is missing, but {} carries released persist versions: a publish would number the parts again from 1, and a world saved by that release would refuse this one. Restore the file (it belongs in version control); nothing published",
                shown(&ledger),
                shown(&file)
            )),
            None => Ok(()),
        }
    }

    fn build_reading(
        &mut self,
        reads: &Reads<'_>,
        write: bool,
        emit_pir: bool,
    ) -> Result<Outcome, String> {
        let mut notes = Vec::new();
        self.recorded = None;
        let stamp = self.host.stamp();
        if stamp != self.host_stamp {
            // Another host: nothing made against the old one is kept, but what the
            // game runs is still what it runs.
            let running = self.db.running().cloned();
            let verify = self.db.verifies();
            self.db = Db::new(self.host.backend()?);
            self.db.set_running(running);
            self.db.set_verify(verify);
            self.held.clear();
            self.dep_sessions.clear();
            self.kept_dirs.clear();
            self.host_stamp = stamp;
            notes.push("patina: the host bundle changed; read again".to_string());
        }
        self.read_mod(reads)?;
        notes.extend(self.read_assets(reads));
        self.read_interfaces(reads);
        let bad = self.read_sources(reads)?;
        if !bad.is_empty() {
            // A script that cannot be read as text: the mod is not all there, so
            // nothing is built of the rest.
            let (raw, diagnostics): (Vec<_>, Vec<_>) = bad.into_iter().unzip();
            return Ok(Outcome {
                built: false,
                summary: format!(
                    "patina: {} has {} error(s); nothing written, so the game keeps the last code that compiled",
                    self.m.id,
                    raw.len()
                ),
                raw,
                diagnostics,
                notes,
                pir: None,
                component: None,
                stats: Stats::default(),
                analysis: None,
            });
        }
        let ledger_path = self.ledger_path();
        // The ledger is the only record of the mod's persist versions: one that
        // cannot be read whole stops the build, and one that is missing where the
        // folder's component carries a release's versions is said. A component of
        // drafts of 1 (a mod never published, whose folder no build gives a ledger)
        // is what this build declares again: nothing starts again.
        let unreadable = |why: &dyn std::fmt::Display| format!("{}: {why}", shown(&ledger_path));
        let ledger = match reads.text(&ledger_path).map_err(|e| unreadable(&e))? {
            Text::Utf8(t) => {
                ShapeLedger::parse(&t).map_err(|e| format!("{}:{e}", shown(&ledger_path)))?
            }
            Text::NotUtf8 { .. } => return Err(unreadable(&"not UTF-8 text")),
            Text::Missing => {
                let component = self.component_path();
                if self
                    .disk
                    .read(&component)
                    .is_ok_and(|bytes| carries_release(&bytes))
                {
                    notes.push(format!(
                        "patina: warning: {} is missing, but {} was built before: persist versions start again at 1, and a game or a saved world that has the earlier build's will refuse this one. Restore the file if you can (it belongs in version control)",
                        shown(&ledger_path),
                        shown(&component)
                    ));
                }
                ShapeLedger::default()
            }
        };
        // What the game runs: for a session that has built nothing, the build the
        // folder's component is, by the shape the component itself carries. No
        // component is no game to compare with; a component from before it carried
        // its shape leaves the comparison to the ledger.
        if self.db.running().is_none() {
            let component = self.component_path();
            match reads
                .bytes(&component)
                .map_err(|e| read_error(&component, e))?
            {
                Some(bytes) => {
                    if let Some(shape) = ReloadShape::from_component(&bytes) {
                        self.db.set_running(Some(shape));
                    }
                }
                None => self.db.set_running(Some(ReloadShape::default())),
            }
        }
        let started = clock();
        // What the game runs until this build is written.
        let running = self.db.running().cloned();
        let build = match self.editor {
            Some(EditorCheck::Front) => self.db.check(&self.m.id, &ledger),
            _ => self.db.build(&self.m.id, &ledger),
        };
        if self.editor.is_some() {
            // An editor's check is no build the game runs: the next one compares
            // with the game too, not with this.
            self.db.set_running(running.clone());
        }
        let took = started.map(|s| s.elapsed()).unwrap_or_default();
        let diagnostics: Vec<String> = build.diagnostics.iter().map(|d| self.render(d)).collect();
        let mut out = Outcome {
            built: false,
            diagnostics,
            notes,
            summary: String::new(),
            pir: None,
            component: None,
            stats: build.stats,
            raw: build.diagnostics,
            analysis: match self.editor {
                Some(EditorCheck::Front) => self.db.analysis(),
                _ => None,
            },
        };
        let Some(linked) = &build.linked else {
            out.summary = format!(
                "patina: {} has {} error(s); nothing written, so the game keeps the last code that compiled",
                self.m.id,
                out.errors()
            );
            return Ok(out);
        };
        if emit_pir {
            let mut pir = String::new();
            for f in &linked.pir.functions {
                if !f.name.starts_with("patina.") && f.name != "cabi_realloc" {
                    pir.push_str(&patina_ir::print::function(f));
                }
            }
            out.pir = Some(pir);
        }
        self.recorded = Some(build.ledger.clone());
        // A shipped component carries the mod's surface, for a dependent built
        // against the package alone [X6; crossmod-1 P]. A development build is the
        // game's, beside its scripts, and keeps its bytes. A contract mod's package
        // holds it as a file of its own [X2; crossmod-1 K, the engine's E3].
        let surface = if (self.ship || self.contract) && self.db.may_be_public() {
            Some(self.db.interface(&self.m.id))
        } else {
            None
        };
        let surface = surface.filter(|s| !s.text.trim().is_empty());
        // A contract mod has no code to load: its package holds its surface, what a
        // dependent built against the package reads [X2; crossmod-1 K].
        if write && self.contract {
            if let Some(s) = &surface {
                self.write(&self.m.dir.join(CONTRACT_SURFACE), &s.to_section())?;
            }
        } else if write && let Err(e) = self.write_package(linked, surface.as_ref()) {
            // The game did not get this build: the next save is compared with the
            // one it has.
            self.db.set_running(running);
            return Err(e);
        }
        let s = build.stats;
        out.built = true;
        let component = self.packaged(linked, surface.as_ref())?;
        let size = component.len();
        out.component = Some(component);
        out.summary = format!(
            "patina: built {} in {} ms ({} KiB{}; parsed {}, checked {} reused {}, lowered {} reused {}){}",
            self.m.id,
            took.as_millis(),
            size.div_ceil(1024),
            if self.ship { ", to ship" } else { "" },
            s.parsed,
            s.checked,
            s.checks_reused,
            s.lowered,
            s.lowers_reused,
            if write {
                format!(" -> {}", self.component_path().display())
            } else {
                String::new()
            }
        );
        Ok(out)
    }
}

/// How often the host bundle's files are looked at: they change when the engine is
/// rebuilt, not when a script is saved.
const HOST_LOOK: Duration = Duration::from_secs(1);

/// How long after a build that could not read or write the next try is made.
pub const RETRY: Duration = Duration::from_secs(1);

/// How long a save in which a script is empty or gone must stay as it is before it
/// is built. An editor that empties a file before it writes it, or deletes it before
/// it renames the new one into place, looks for a moment like a script deleted, and
/// built that way the package loses the script's components: the engine then takes
/// them off every entity, their values with them.
pub const HALF_SAVED_WAIT: Duration = Duration::from_secs(1);

/// Whether `now` shows a script the last build read as empty or gone.
fn half_saved(built: &Record, now: &Record) -> bool {
    now.iter().any(|(path, mark)| {
        let script = path.extension().is_some_and(|e| e == "pta");
        let had_text = matches!(built.get(path), Some(Mark::File(Some(s))) if s.len > 0);
        let empty = match mark {
            Mark::File(None) => true,
            Mark::File(Some(s)) => s.len == 0,
            Mark::Dir(_) => false,
        };
        script && had_text && empty
    })
}

/// `patina watch`: a session rebuilt whenever what it read changes. [`Watcher::poll`]
/// is called with the time since the watch started, by the command line every tenth
/// of a second and by tests as they please.
///
/// A save is built once its files are still: when two polls in a row see the same
/// change. A save of several files, or of one written in pieces, is then built
/// whole. A save in which a script is empty or gone waits [`HALF_SAVED_WAIT`].
pub struct Watcher {
    pub session: Session,
    /// The session's mods that depend on this one, built again with it
    /// ([`Session::build_with_dependents`]).
    pub dependents: Vec<Session>,
    host_looked: Duration,
    /// The change the last poll saw, and when it was first seen.
    seen: Option<(Record, Duration)>,
    /// A build that could not read or write: what it said, and when to try again.
    failed: Option<(String, Duration)>,
}

impl Watcher {
    /// Start watching: the first build is the caller's ([`Session::build`]).
    pub fn new(session: Session) -> Self {
        Watcher {
            session,
            dependents: Vec::new(),
            host_looked: Duration::ZERO,
            seen: None,
            failed: None,
        }
    }

    /// Build, and keep a build that could not read or write for another try: it is
    /// said once, then tried again every [`RETRY`] until it works or the save is
    /// taken back.
    fn attempt(&mut self, now: Duration) -> Option<Result<Outcome, String>> {
        if self.failed.as_ref().is_some_and(|(_, at)| now < *at) {
            return None;
        }
        self.seen = None;
        match self.session.build_with_dependents(&mut self.dependents) {
            Ok(out) => {
                self.failed = None;
                Some(Ok(out))
            }
            Err(e) => {
                let said = self.failed.as_ref().is_some_and(|(what, _)| *what == e);
                self.failed = Some((e.clone(), now + RETRY));
                (!said).then_some(Err(e))
            }
        }
    }

    /// Look at the disk; build if what the last build read has changed and is
    /// still. `None` when there was nothing to do, or nothing new to say.
    pub fn poll(&mut self, now: Duration) -> Option<Result<Outcome, String>> {
        let look = self.session.look();
        if look == *self.session.record() {
            self.seen = None;
            if now.saturating_sub(self.host_looked) < HOST_LOOK {
                return None;
            }
            self.host_looked = now;
            if !self.session.host_changed() {
                // Nothing to build: a save that failed was taken back.
                self.failed = None;
                return None;
            }
            return self.attempt(now);
        }
        let since = match &self.seen {
            Some((seen, since)) if *seen == look => *since,
            _ => {
                // Changed since the last poll: it may still be changing.
                self.seen = Some((look, now));
                return None;
            }
        };
        if half_saved(self.session.record(), &look) && now.saturating_sub(since) < HALF_SAVED_WAIT {
            return None;
        }
        self.attempt(now)
    }
}
