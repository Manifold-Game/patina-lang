//! Which program runs a host, and where the front-end keeps its files.
//!
//! For host `<id>` the program is the first of:
//!
//! 1. a link: `patina hosts link <id> <path>` recorded it in `hosts.toml`;
//! 2. a sibling: `patina-<id>` in the front-end's own folder;
//! 3. `patina-<id>` on `PATH`, with `PATHEXT`'s extensions on Windows.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::route::valid_id;
use super::{Failure, Kind};

/// How a host's program was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    Link,
    Sibling,
    Path,
}

impl Found {
    /// As `which --json` says it.
    pub fn as_str(self) -> &'static str {
        match self {
            Found::Link => "link",
            Found::Sibling => "sibling",
            Found::Path => "path",
        }
    }
}

/// A host's program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub id: String,
    pub path: PathBuf,
    pub found: Found,
}

/// Where host programs are looked for.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// The links, by host id.
    pub links: BTreeMap<String, PathBuf>,
    /// The front-end's own folder.
    pub front_dir: Option<PathBuf>,
    /// `PATH`'s folders.
    pub path_dirs: Vec<PathBuf>,
    /// The extensions a program may have: `PATHEXT`'s on Windows (`.exe`), none
    /// elsewhere.
    pub exts: Vec<String>,
}

impl Places {
    /// The places this process sees: the links given, its own folder, `PATH`.
    pub fn from_env(links: BTreeMap<String, PathBuf>) -> Places {
        let front_dir = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf));
        let path_dirs = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect())
            .unwrap_or_default();
        Places {
            links,
            front_dir,
            path_dirs,
            exts: exts(std::env::var("PATHEXT").ok().as_deref()),
        }
    }

    /// The program for host `id`, or none. A link whose file is gone is an error, not
    /// a reason to run another program.
    pub fn program(&self, id: &str) -> Result<Option<Program>, Failure> {
        if let Some(path) = self.links.get(id) {
            if !path.is_file() {
                return Err(Failure::new(
                    Kind::BrokenLink,
                    format!(
                        "the link for host \"{id}\" names {}, which is not there",
                        path.display()
                    ),
                )
                .hint(format!(
                    "build it, link another with `patina hosts link {id} <path>`, or remove the link with `patina hosts unlink {id}`"
                ))
                .host(id));
            }
            return Ok(Some(Program {
                id: id.into(),
                path: path.clone(),
                found: Found::Link,
            }));
        }
        if let Some(path) = self
            .front_dir
            .as_deref()
            .and_then(|d| candidate(d, id, &self.exts))
        {
            return Ok(Some(Program {
                id: id.into(),
                path,
                found: Found::Sibling,
            }));
        }
        Ok(self
            .path_dirs
            .iter()
            .find_map(|d| candidate(d, id, &self.exts))
            .map(|path| Program {
                id: id.into(),
                path,
                found: Found::Path,
            }))
    }

    /// The linked hosts and the front-end's siblings, a link first where both name a
    /// host: the hosts whose owned manifests routing knows. One that is only on `PATH`
    /// is reached by the id its `patina.toml` names, so no command on a project scans
    /// `PATH` ([`Places::all`] does, for `hosts` and `new`).
    pub fn known(&self) -> Vec<Program> {
        let mut out: Vec<Program> = self
            .links
            .iter()
            .map(|(id, path)| Program {
                id: id.clone(),
                path: path.clone(),
                found: Found::Link,
            })
            .collect();
        if let Some(dir) = &self.front_dir {
            for p in in_folder(dir, &self.exts, Found::Sibling) {
                if !out.iter().any(|o| o.id == p.id) {
                    out.push(p);
                }
            }
        }
        out
    }

    /// Every host it can find: the known ones, then those on `PATH` that no link or
    /// sibling already names (for `patina hosts`, and `patina new`'s choice of host).
    pub fn all(&self) -> Vec<Program> {
        let mut out = self.known();
        for dir in &self.path_dirs {
            for p in in_folder(dir, &self.exts, Found::Path) {
                if !out.iter().any(|o| o.id == p.id) {
                    out.push(p);
                }
            }
        }
        out
    }
}

/// The extensions a program may have: `pathext`'s (Windows' `PATHEXT`, lowercased),
/// else the default; on other systems, none.
pub fn exts(pathext: Option<&str>) -> Vec<String> {
    if !cfg!(windows) {
        return vec![String::new()];
    }
    let list = pathext
        .filter(|p| !p.trim().is_empty())
        .unwrap_or(".COM;.EXE;.BAT;.CMD");
    list.split(';')
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| e.starts_with('.') && e.len() > 1)
        .collect()
}

/// `patina-<id>` in `dir` with the first of `exts` that is there and can run.
pub fn candidate(dir: &Path, id: &str, exts: &[String]) -> Option<PathBuf> {
    exts.iter()
        .map(|ext| dir.join(format!("patina-{id}{ext}")))
        .find(|p| runnable(p))
}

/// The host programs in `dir`: each `patina-<id>` with a valid id, by id.
fn in_folder(dir: &Path, exts: &[String], found: Found) -> Vec<Program> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|name| {
            let lower = name.to_ascii_lowercase();
            let rest = lower.strip_prefix("patina-")?;
            exts.iter()
                .find_map(|ext| rest.strip_suffix(ext.as_str()))
                .filter(|id| valid_id(id))
                .map(str::to_string)
        })
        .collect();
    ids.sort();
    ids.dedup();
    ids.into_iter()
        .filter_map(|id| candidate(dir, &id, exts).map(|path| Program { id, path, found }))
        .collect()
}

/// Whether `path` is a file this system can run.
fn runnable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// The folder the front-end's user files are in: `PATINA_HOME` if set, else the
/// system's per-user configuration folder's `patina`.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(home) = patina_home() {
        return Some(home);
    }
    let var = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library").join("Application Support"))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config")))
    };
    base.map(|b| b.join("patina"))
}

/// The folder the front-end's cache is in: `PATINA_HOME` if set, else the system's
/// per-user cache folder's `patina`.
pub fn cache_dir() -> Option<PathBuf> {
    if let Some(home) = patina_home() {
        return Some(home);
    }
    let var = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library").join("Caches"))
    } else {
        var("XDG_CACHE_HOME").or_else(|| var("HOME").map(|h| h.join(".cache")))
    };
    base.map(|b| b.join("patina"))
}

fn patina_home() -> Option<PathBuf> {
    std::env::var_os("PATINA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The links file's name, in [`config_dir`].
pub const LINKS_FILE: &str = "hosts.toml";

/// The links in `text`, a `hosts.toml`: `<id> = '<path>'` lines under `[links]`. Its
/// name, for messages, is `file`.
pub fn parse_links(text: &str, file: &Path) -> Result<BTreeMap<String, PathBuf>, Failure> {
    let mut links = BTreeMap::new();
    let mut in_links = false;
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_links = line == "[links]";
            continue;
        }
        if !in_links {
            continue;
        }
        let bad = || {
            Failure::new(
                Kind::Config,
                format!("{}:{}: not a link: {line}", file.display(), n + 1),
            )
            .hint("a link is `<id> = '<path>'` under `[links]`; fix or delete the file, then `patina hosts link` again")
        };
        let (id, value) = line.split_once('=').ok_or_else(bad)?;
        let id = id.trim();
        let path = toml_string(value.trim()).ok_or_else(bad)?;
        if !valid_id(id) {
            return Err(bad());
        }
        links.insert(id.to_string(), PathBuf::from(path));
    }
    Ok(links)
}

/// The text of a `hosts.toml` holding `links`.
pub fn links_text(links: &BTreeMap<String, PathBuf>) -> String {
    let mut out = String::from(
        "# Host programs named with `patina hosts link <id> <path>`: a development build\n\
         # of each. `patina hosts unlink <id>` removes one.\n[links]\n",
    );
    for (id, path) in links {
        out.push_str(&format!("{id} = {}\n", toml_quote(&path.to_string_lossy())));
    }
    out
}

/// `s` as a TOML string: a literal string (`'…'`, no escapes) when it can be, else a
/// basic one.
fn toml_quote(s: &str) -> String {
    if !s.contains(['\'', '\n', '\r']) {
        return format!("'{s}'");
    }
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The text of a TOML string value (`'…'` or `"…"`), with what may follow it only a
/// comment.
fn toml_string(value: &str) -> Option<String> {
    let rest_ok = |rest: &str| {
        let rest = rest.trim();
        rest.is_empty() || rest.starts_with('#')
    };
    if let Some(body) = value.strip_prefix('\'') {
        let end = body.find('\'')?;
        return rest_ok(&body[end + 1..]).then(|| body[..end].to_string());
    }
    let body = value.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = body.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return rest_ok(&body[i + 1..]).then_some(out),
            '\\' => match chars.next()?.1 {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = (0..4).filter_map(|_| chars.next().map(|c| c.1)).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                _ => return None,
            },
            c => out.push(c),
        }
    }
    None
}

#[cfg(test)]
#[path = "../../tests/src/front/find_test.rs"]
mod tests;
