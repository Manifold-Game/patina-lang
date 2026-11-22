//! `patina lsp`: the language server's mods, as the command line finds them on disk
//! (spec `specs/tools-lsp.md`, section 2).
//!
//! Each mod folder an editor has files of is a driver [`Session`], checked through
//! an [`Overlay`] disk that answers an open file with the editor's buffer: the editor
//! checks what `patina check` would if every buffer were saved. The host bundle is
//! read once and shared by every session ([`SharedHost`]).
//!
//! - A file's mod is the nearest folder above it with a `mod.toml`.
//! - The host bundle: `--engine`, the client's `initializationOptions.engine`,
//!   `PATINA_MANIFOLD_ENGINE`, or an `engine/` checkout in a folder above the mod, or the
//!   SDK an installed `patina` carries for the mod's `[package] sdk` (`crate::install`).
//! - A mod's `--with` folders: those given to `patina lsp` or in
//!   `initializationOptions.with`, and its folder's siblings whose `mod.toml` id it
//!   lists under `[deps]` (spec C-L4).

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use patina_lsp::{Checked, Mods};
use patina_manifold::Backend;
use serde_json::Value;

use crate::disk::{Disk, RealDisk, Stamp};
use crate::driver::{
    EditorCheck, EngineCheckout, Host, Session, deps_of_mod_toml, package_of_mod_toml,
};

/// The file system with the editor's open buffers laid over it. Writes are refused:
/// the language server builds nothing.
#[derive(Default)]
pub struct Overlay {
    open: RefCell<BTreeMap<PathBuf, (String, u128)>>,
    edits: Cell<u128>,
}

impl Overlay {
    pub fn set(&self, path: &Path, text: Option<String>) {
        let mut open = self.open.borrow_mut();
        match text {
            Some(t) => {
                self.edits.set(self.edits.get() + 1);
                open.insert(path.to_path_buf(), (t, self.edits.get()));
            }
            None => {
                open.remove(path);
            }
        }
    }
}

impl Disk for Overlay {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        match self.open.borrow().get(path) {
            Some((t, _)) => Ok(t.clone().into_bytes()),
            None => RealDisk.read(path),
        }
    }

    fn list(&self, dir: &Path) -> Vec<(String, bool)> {
        let mut entries = RealDisk.list(dir);
        // A file the editor has made and not saved yet is in its folder too.
        for p in self.open.borrow().keys() {
            if p.parent() == Some(dir)
                && let Some(name) = p.file_name().map(|n| n.to_string_lossy().into_owned())
                && !entries.iter().any(|(n, _)| *n == name)
            {
                entries.push((name, false));
            }
        }
        entries
    }

    fn stamp(&self, path: &Path) -> Option<Stamp> {
        match self.open.borrow().get(path) {
            Some((t, edit)) => Some(Stamp {
                modified: *edit,
                len: t.len() as u64,
            }),
            None => RealDisk.stamp(path),
        }
    }

    fn write(&self, path: &Path, _bytes: &[u8]) -> Result<(), String> {
        Err(format!(
            "{}: the language server writes nothing",
            path.display()
        ))
    }

    fn delete(&self, path: &Path) -> Result<(), String> {
        Err(format!(
            "{}: the language server writes nothing",
            path.display()
        ))
    }
}

/// One engine checkout's bundle, read once for every session and again only when
/// its files change, looked at no more than once a second (as `patina watch` does).
pub struct SharedHost {
    checkout: EngineCheckout,
    looked: Cell<Option<(Instant, u64)>>,
    backend: RefCell<Option<(u64, Arc<Backend>)>>,
}

impl SharedHost {
    pub fn new(engine: PathBuf) -> Self {
        SharedHost {
            checkout: EngineCheckout(engine),
            looked: Cell::new(None),
            backend: RefCell::new(None),
        }
    }
}

const HOST_LOOK: Duration = Duration::from_secs(1);

impl Host for SharedHost {
    fn stamp(&self) -> u64 {
        if let Some((at, stamp)) = self.looked.get()
            && at.elapsed() < HOST_LOOK
        {
            return stamp;
        }
        let stamp = self.checkout.stamp();
        self.looked.set(Some((Instant::now(), stamp)));
        stamp
    }

    fn backend(&self) -> Result<Arc<Backend>, String> {
        let stamp = self.stamp();
        if let Some((s, b)) = &*self.backend.borrow()
            && *s == stamp
        {
            return Ok(Arc::clone(b));
        }
        let b = self.checkout.backend()?;
        *self.backend.borrow_mut() = Some((stamp, Arc::clone(&b)));
        Ok(b)
    }
}

/// A session and the `--with` folders it was opened with.
struct Opened {
    session: Session,
    with: Vec<PathBuf>,
}

/// The mods of the folders an editor has files in.
pub struct FolderMods {
    overlay: Rc<Overlay>,
    /// `--engine`, or the client's `engine`.
    engine: Option<PathBuf>,
    /// `--with`, and the client's `with`.
    with: Vec<PathBuf>,
    hosts: BTreeMap<PathBuf, Rc<SharedHost>>,
    sessions: BTreeMap<PathBuf, Opened>,
}

impl FolderMods {
    pub fn new(engine: Option<PathBuf>, with: Vec<PathBuf>) -> Self {
        FolderMods {
            overlay: Rc::new(Overlay::default()),
            engine,
            with,
            hosts: BTreeMap::new(),
            sessions: BTreeMap::new(),
        }
    }

    fn text_at(&self, path: &Path) -> Option<String> {
        String::from_utf8(self.overlay.read(path).ok()?).ok()
    }

    /// The engine checkout whose bundle checks the mod in `root`.
    fn engine_for(&self, root: &Path) -> Option<PathBuf> {
        if let Some(e) = &self.engine {
            return Some(e.clone());
        }
        if let Some(e) = std::env::var_os("PATINA_MANIFOLD_ENGINE") {
            return Some(PathBuf::from(e));
        }
        root.ancestors()
            .map(|a| a.join("engine"))
            .find(|e| e.join("crates/manifold-contract").is_dir())
            // An installed patina's own SDK for the mod (`patina::install`).
            .or_else(|| {
                let install = crate::install::root()?;
                let track = self
                    .text_at(&root.join("mod.toml"))
                    .and_then(|t| crate::install::package_value(&t, "sdk"));
                crate::install::sdk(&install, track.as_deref())
            })
    }

    /// The `--with` folders of the mod in `root`: those given, then its siblings
    /// whose id it lists under `[deps]`.
    fn with_for(&self, root: &Path) -> Vec<PathBuf> {
        let mut with = self.with.clone();
        let Some(toml) = self.text_at(&root.join("mod.toml")) else {
            return with;
        };
        let deps: Vec<String> = deps_of_mod_toml(&toml)
            .into_iter()
            .map(|(d, _)| d)
            .collect();
        let Some(parent) = root.parent() else {
            return with;
        };
        let mut siblings: Vec<(String, bool)> = self.overlay.list(parent);
        siblings.sort();
        for (name, is_dir) in siblings {
            let dir = parent.join(&name);
            if !is_dir || dir == root || with.contains(&dir) {
                continue;
            }
            let id = self
                .text_at(&dir.join("mod.toml"))
                .and_then(|t| package_of_mod_toml(&t).0);
            if id.is_some_and(|id| deps.contains(&id)) {
                with.push(dir);
            }
        }
        with
    }

    fn session(&mut self, root: &Path) -> Result<&mut Session, String> {
        let with = self.with_for(root);
        let reopen = self.sessions.get(root).is_none_or(|o| o.with != with);
        if reopen {
            let engine = self.engine_for(root).ok_or(
                "no host bundle: start `patina lsp --engine <Manifold checkout>`, set PATINA_MANIFOLD_ENGINE, give the client's initializationOptions.engine, or install patina with the mod's SDK",
            )?;
            let host = Rc::clone(
                self.hosts
                    .entry(engine.clone())
                    .or_insert_with(|| Rc::new(SharedHost::new(engine))),
            );
            let session =
                Session::open(Rc::clone(&self.overlay) as Rc<dyn Disk>, host, root, &with)?;
            self.sessions
                .insert(root.to_path_buf(), Opened { session, with });
        }
        Ok(&mut self.sessions.get_mut(root).expect("opened above").session)
    }
}

impl Mods for FolderMods {
    fn configure(&mut self, options: &Value) {
        if let Some(e) = options.get("engine").and_then(Value::as_str) {
            self.engine.get_or_insert_with(|| PathBuf::from(e));
        }
        if let Some(list) = options.get("with").and_then(Value::as_array) {
            self.with
                .extend(list.iter().filter_map(Value::as_str).map(PathBuf::from));
        }
    }

    fn mod_of(&mut self, file: &Path) -> Option<PathBuf> {
        file.ancestors()
            .skip(1)
            .find(|d| self.overlay.stamp(&d.join("mod.toml")).is_some())
            .map(Path::to_path_buf)
    }

    fn set_buffer(&mut self, file: &Path, text: Option<String>) {
        self.overlay.set(file, text);
    }

    fn check(&mut self, root: &Path, full: bool) -> Result<Checked, String> {
        let started = Instant::now();
        let session = self.session(root)?;
        let out = session.check_for_editor(if full {
            EditorCheck::Full
        } else {
            EditorCheck::Front
        })?;
        Ok(Checked {
            diagnostics: out.raw,
            analysis: out.analysis,
            notes: out.notes,
            took: started.elapsed(),
        })
    }

    fn text(&mut self, file: &Path) -> Option<String> {
        self.text_at(file)
    }

    fn version_of(&mut self, root: &Path, module: &str) -> Option<String> {
        let dir = self.folder_of(root, module)?;
        version_of_mod_toml(&self.text_at(&dir.join("mod.toml"))?)
    }

    fn prelude_text(&mut self, root: &Path) -> Option<String> {
        let engine = self.engine_for(root)?;
        let host = self
            .hosts
            .entry(engine.clone())
            .or_insert_with(|| Rc::new(SharedHost::new(engine)));
        let backend = host.backend().ok()?;
        Some(patina_manifold::bindings::prelude_text(
            &backend.hooks.fail_codes,
        ))
    }

    fn folder_of(&mut self, root: &Path, module: &str) -> Option<PathBuf> {
        self.with_for(root).into_iter().find(|dir| {
            self.text_at(&dir.join("mod.toml"))
                .and_then(|t| package_of_mod_toml(&t).0)
                .as_deref()
                == Some(module)
        })
    }

    fn keep(&mut self, name: &str, text: &str) -> Option<PathBuf> {
        keep_file(&std::env::temp_dir(), name, text)
    }

    fn collect_types(&mut self) -> bool {
        // Everything here that holds the compiler's types: the sessions (their
        // databases, the dependencies' surfaces, what the game runs) and the hosts'
        // preludes. The next check of each mod opens it again.
        self.sessions.clear();
        self.hosts.clear();
        // SAFETY: `patina lsp` checks on this thread alone and keeps types nowhere
        // else: the sessions and hosts are dropped above, the server has dropped its
        // analyses, and it collects between messages, when no check is running.
        unsafe { patina_sema::ty::collect() };
        true
    }
}

/// A read-only copy of `text` named `name`, in a folder under `dir` named for the
/// text's hash (so a copy never changes once written): what a definition in the
/// host's prelude or a dependency's surface opens.
pub fn keep_file(dir: &Path, name: &str, text: &str) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    text.hash(&mut h);
    let folder = dir.join(format!("patina-lsp-{:016x}", h.finish()));
    let path = folder.join(name);
    if std::fs::read_to_string(&path).ok().as_deref() == Some(text) {
        return Some(path);
    }
    std::fs::create_dir_all(&folder).ok()?;
    let tmp = folder.join(format!(".{name}.{}", std::process::id()));
    std::fs::write(&tmp, text).ok()?;
    let mut perms = std::fs::metadata(&tmp).ok()?.permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&tmp, perms).ok()?;
    // Another server may have written the same copy meanwhile: either is it.
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    path.exists().then_some(path)
}

/// `[package] version` of a `mod.toml`.
pub fn version_of_mod_toml(text: &str) -> Option<String> {
    let mut in_package = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_package = l == "[package]";
            continue;
        }
        if in_package
            && let Some((k, v)) = l.split_once('=')
            && k.trim() == "version"
        {
            return Some(v.trim().trim_matches('"').to_string());
        }
    }
    None
}

/// `patina lsp [--engine <checkout>] [--with <folder>]...`: serve on stdin and
/// stdout until the client says `exit`. Returns the exit code.
pub fn run(args: &[String]) -> Result<i32, String> {
    let mut engine = None;
    let mut with = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--engine" => engine = it.next().map(PathBuf::from),
            "--with" => with.extend(it.next().map(PathBuf::from)),
            // Clients pass `--stdio`; stdio is the only transport.
            "--stdio" => {}
            other => return Err(format!("patina lsp: unknown argument `{other}`")),
        }
    }
    let mods = FolderMods::new(engine, with);
    Ok(patina_lsp::serve(
        io::BufReader::new(io::stdin()),
        io::stdout(),
        Box::new(mods),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_file_is_written_once_and_read_only() {
        let dir = std::env::temp_dir().join(format!("patina-keep-test-{}", std::process::id()));
        let p = keep_file(&dir, "manifold.pta", "host type Item: asset(item)\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            "host type Item: asset(item)\n"
        );
        assert!(std::fs::metadata(&p).unwrap().permissions().readonly());
        assert_eq!(
            keep_file(&dir, "manifold.pta", "host type Item: asset(item)\n"),
            Some(p.clone())
        );
        let other = keep_file(&dir, "manifold.pta", "host type Sound: asset(sound)\n").unwrap();
        assert_ne!(other, p);
        // Read-only files are removed by making their folder's files writable first.
        for f in [&p, &other] {
            let mut perms = std::fs::metadata(f).unwrap().permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            std::fs::set_permissions(f, perms).unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_mod_toml_says_its_version() {
        let t = "[package]\nid = \"a\"\nversion = \"0.3.1\"\n[deps]\nversion = \"9\"\n";
        assert_eq!(version_of_mod_toml(t).as_deref(), Some("0.3.1"));
        assert_eq!(version_of_mod_toml("[deps]\nversion = \"1\"\n"), None);
    }

    #[test]
    fn the_overlay_answers_open_files_and_lists_unsaved_ones() {
        let o = Overlay::default();
        let dir = std::env::temp_dir();
        let p = dir.join("patina-lsp-overlay-test-unsaved.pta");
        assert!(o.stamp(&p).is_none());
        o.set(&p, Some("component A {}".into()));
        assert_eq!(o.read(&p).unwrap(), b"component A {}");
        assert!(
            o.list(&dir)
                .iter()
                .any(|(n, d)| n == "patina-lsp-overlay-test-unsaved.pta" && !d)
        );
        let first = o.stamp(&p).unwrap();
        o.set(&p, Some("component B {}".into()));
        assert_ne!(o.stamp(&p).unwrap(), first, "an edit is a change");
        assert!(o.write(&p, b"x").is_err());
        o.set(&p, None);
        assert!(o.stamp(&p).is_none());
    }
}
