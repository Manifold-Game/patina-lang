//! `patina lsp`: the language server ([`patina_lsp`]) over toy projects, as the
//! command line finds them on disk.
//!
//! - A file's project is the nearest folder above it with a `patina.toml`, as
//!   `patina check <dir>` reads one; a file in no project is checked for its syntax
//!   alone.
//! - A project's scripts are every `.pta` under its `scripts/` folder, each read from
//!   the editor's buffer when the editor has it open, else from the disk: the editor
//!   checks what `patina check` would if every buffer were saved.
//! - A check on each edit is the front end alone, which keeps what hover, completion
//!   and go to definition read; the check on an open or a save builds the mod as
//!   `patina check` does.
//! - A definition in the host goes to a read-only copy of the toy's prelude.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use patina_backend::{HostBackend, PreludeSource, ShapeLedger};
use patina_db::Db;
use patina_lsp::{Checked, Mods};

use crate::ToyHost;
use crate::factory::package_value;

/// The manifest that makes a folder a toy project.
const MANIFEST: &str = "patina.toml";

/// One project's database, kept between checks so an edit re-checks only what it
/// changed.
struct Project {
    db: Db,
    /// The scripts the last check gave the database, by their path in the project.
    files: Vec<String>,
}

/// The toy projects of the files an editor has open.
#[derive(Default)]
pub struct ToyMods {
    /// The editor's buffers, by path: what a check reads in place of the disk.
    open: BTreeMap<PathBuf, String>,
    projects: BTreeMap<PathBuf, Project>,
}

impl ToyMods {
    fn read(&self, path: &Path) -> Option<String> {
        match self.open.get(path) {
            Some(t) => Some(t.clone()),
            None => std::fs::read_to_string(path).ok(),
        }
    }

    fn exists(&self, path: &Path) -> bool {
        self.open.contains_key(path) || path.is_file()
    }

    /// Every script of the project in `root`, by its path in the project
    /// (`scripts/main.pta`), with its text: on the disk or only in the editor.
    fn scripts(&self, root: &Path) -> Vec<(String, String)> {
        let dir = root.join("scripts");
        let mut paths = Vec::new();
        walk(&dir, &mut paths);
        // A script the editor has made and not saved yet is the project's too.
        for p in self.open.keys() {
            if p.starts_with(&dir)
                && p.extension().is_some_and(|x| x == "pta")
                && !paths.contains(p)
            {
                paths.push(p.clone());
            }
        }
        paths.sort();
        paths
            .into_iter()
            .filter_map(|p| {
                let text = self.read(&p)?;
                let rel = p.strip_prefix(root).ok()?;
                let rel: Vec<String> = rel
                    .iter()
                    .map(|c| c.to_string_lossy().into_owned())
                    .collect();
                Some((rel.join("/"), text))
            })
            .collect()
    }
}

/// Every `.pta` file under `dir`, outside `target/` and hidden folders.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if !name.starts_with('.') && name != "target" {
                walk(&p, out);
            }
        } else if p.extension().is_some_and(|x| x == "pta") {
            out.push(p);
        }
    }
}

impl Mods for ToyMods {
    fn mod_of(&mut self, file: &Path) -> Option<PathBuf> {
        file.ancestors()
            .skip(1)
            .find(|d| self.exists(&d.join(MANIFEST)))
            .map(Path::to_path_buf)
    }

    fn set_buffer(&mut self, file: &Path, text: Option<String>) {
        match text {
            Some(t) => self.open.insert(file.to_path_buf(), t),
            None => self.open.remove(file),
        };
    }

    fn check(&mut self, root: &Path, full: bool) -> Result<Checked, String> {
        let started = Instant::now();
        let manifest = root.join(MANIFEST);
        let name = self
            .read(&manifest)
            .and_then(|t| package_value(&t, "name"))
            .ok_or_else(|| format!("{}: `[package]` names no `name`", manifest.display()))?;
        let scripts = self.scripts(root);
        let project = self
            .projects
            .entry(root.to_path_buf())
            .or_insert_with(|| Project {
                db: Db::new(ToyHost.backend() as Arc<dyn HostBackend>),
                files: Vec::new(),
            });
        for gone in &project.files {
            if !scripts.iter().any(|(p, _)| p == gone) {
                project.db.remove_file(gone);
            }
        }
        project.files = scripts.iter().map(|(p, _)| p.clone()).collect();
        for (path, text) in scripts {
            project.db.set_file(&path, text);
        }
        let mut notes = Vec::new();
        if project.files.is_empty() {
            notes.push(format!("{}: no scripts under `scripts/`", root.display()));
        }
        let ledger = ShapeLedger::default();
        project.db.set_keep_analysis(!full);
        let (diagnostics, analysis) = if full {
            (project.db.build(&name, &ledger).diagnostics, None)
        } else {
            let checked = project.db.check(&name, &ledger);
            (checked.diagnostics, project.db.analysis())
        };
        Ok(Checked {
            diagnostics,
            analysis,
            notes,
            took: started.elapsed(),
        })
    }

    fn text(&mut self, file: &Path) -> Option<String> {
        self.read(file)
    }

    fn prelude(&mut self, _root: &Path) -> Option<PreludeSource> {
        Some(ToyHost.prelude_source())
    }

    fn keep(&mut self, name: &str, text: &str) -> Option<PathBuf> {
        keep_file(&std::env::temp_dir(), name, text)
    }

    fn collect_types(&mut self) -> bool {
        // The projects' databases (and their backends' preludes) are all that holds
        // the compiler's types here. The next check of each project opens it again.
        self.projects.clear();
        // SAFETY: `patina lsp` checks on this thread alone and keeps types nowhere
        // else: the databases are dropped above, the server has dropped its analyses,
        // and it collects between messages, when no check is running.
        unsafe { patina_sema::ty::collect() };
        true
    }
}

/// A read-only copy of `text` named `name`, in a folder under `dir` named for the
/// text's hash (so a copy never changes once written): what a definition in the
/// toy's prelude opens.
fn keep_file(dir: &Path, name: &str, text: &str) -> Option<PathBuf> {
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

/// `patina lsp [--stdio]`: serve on stdin and stdout until the client says `exit`.
/// Returns the exit code.
pub fn run(args: &[String]) -> Result<i32, String> {
    for a in args {
        match a.as_str() {
            // Clients pass `--stdio`; stdio is the only transport.
            "--stdio" => {}
            other => return Err(format!("`lsp` doesn't take `{other}`")),
        }
    }
    Ok(patina_lsp::serve(
        io::BufReader::new(io::stdin()),
        io::stdout(),
        Box::new(ToyMods::default()),
    ))
}
