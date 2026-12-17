//! Which host a path belongs to: the nearest folder at or above it that holds a
//! project manifest decides.
//!
//! - A manifest a known host owns (Manifold's `mod.toml`) is that host's project.
//! - `patina.toml` is the project of the host its `[package] host` names. One that
//!   names none, or names something that is not a host id, is an error: the core
//!   guesses no host.
//! - Both in one folder: the owned manifest wins.

use std::path::{Path, PathBuf};

use super::{Failure, Kind};

/// The core's own manifest, which names its host.
pub const PATINA_TOML: &str = "patina.toml";

/// The longest host id.
pub const MAX_ID: usize = 32;

/// What a host id is, for messages.
pub const ID_RULE: &str =
    "a host id is a lowercase word: a letter, then letters, digits and `-`, at most 32 characters";

/// Whether `id` is a host id: `[a-z][a-z0-9-]*`, at most [`MAX_ID`] characters. An id
/// is never a path, so a project file can't name a program to run.
pub fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    id.len() <= MAX_ID
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Whether `name` can be a manifest a host owns: a plain file name, not the core's
/// own `patina.toml`.
pub fn valid_manifest(name: &str) -> bool {
    !name.is_empty()
        && name != PATINA_TOML
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
}

/// A known host's owned manifests, as routing sees them.
#[derive(Clone, Copy, Debug)]
pub struct Owner<'a> {
    pub id: &'a str,
    pub manifests: &'a [String],
}

/// A project: its host, its folder, and the manifest that decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub host: String,
    pub dir: PathBuf,
    pub manifest: PathBuf,
}

/// `[package]`'s `host` in a `patina.toml`: `Some` of the value as written (a quoted
/// string's text, else the bare value, which is never a valid id), `None` when there
/// is no `host` key.
pub fn package_host(text: &str) -> Option<String> {
    let mut in_package = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            let header = line.split('#').next().unwrap_or("").trim();
            in_package = header == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "host" {
            continue;
        }
        let value = value.trim();
        for quote in ['"', '\''] {
            if let Some(rest) = value.strip_prefix(quote) {
                return Some(rest.split(quote).next().unwrap_or("").to_string());
            }
        }
        return Some(value.split('#').next().unwrap_or("").trim().to_string());
    }
    None
}

/// The project `start` (a folder or a file) is in: the nearest folder at or above it
/// holding a manifest, read as the module says.
pub fn find_project(start: &Path, owners: &[Owner]) -> Result<Project, Failure> {
    let start = std::path::absolute(start).unwrap_or_else(|_| start.to_path_buf());
    let first = if start.is_file() {
        start
            .parent()
            .map_or_else(|| start.clone(), Path::to_path_buf)
    } else {
        start.clone()
    };
    for dir in first.ancestors() {
        let mut owned: Vec<(&str, PathBuf)> = Vec::new();
        for owner in owners {
            let held = owner
                .manifests
                .iter()
                .filter(|m| valid_manifest(m))
                .map(|m| dir.join(m))
                .find(|m| m.is_file());
            if let Some(manifest) = held
                && !owned.iter().any(|(id, _)| *id == owner.id)
            {
                owned.push((owner.id, manifest));
            }
        }
        if owned.len() > 1 {
            let which: Vec<String> = owned
                .iter()
                .map(|(id, m)| format!("{id} owns {}", file_name(m)))
                .collect();
            return Err(Failure::new(
                Kind::Ambiguous,
                format!(
                    "{} is a project of several hosts ({})",
                    dir.display(),
                    which.join(", ")
                ),
            )
            .hint("name the one to run with `--host <id>`")
            .project(dir));
        }
        if let Some((id, manifest)) = owned.pop() {
            return Ok(Project {
                host: id.to_string(),
                dir: dir.to_path_buf(),
                manifest,
            });
        }
        let manifest = dir.join(PATINA_TOML);
        if manifest.is_file() {
            return patina_toml(dir, manifest);
        }
    }
    let mut looked = vec![PATINA_TOML.to_string()];
    for owner in owners {
        for m in owner.manifests.iter().filter(|m| valid_manifest(m)) {
            if !looked.contains(m) {
                looked.push(m.clone());
            }
        }
    }
    Err(Failure::new(
        Kind::NoProject,
        format!(
            "no patina project in {} or any folder above it",
            first.display()
        ),
    )
    .hint(format!(
        "looked for {}; to run outside a project, name the host with `--host <id>`",
        looked.join(", ")
    )))
}

/// The project whose `patina.toml` is `manifest`, in `dir`.
fn patina_toml(dir: &Path, manifest: PathBuf) -> Result<Project, Failure> {
    let text = std::fs::read_to_string(&manifest)
        .map_err(|e| Failure::new(Kind::Io, format!("{}: {e}", manifest.display())).project(dir))?;
    let Some(host) = package_host(&text) else {
        return Err(Failure::new(
            Kind::NoHostNamed,
            format!("{} names no host", manifest.display()),
        )
        .hint("add `host = \"<id>\"` under `[package]`: `host = \"toy\"` for the toy host")
        .project(dir)
        .manifest(&manifest));
    };
    if !valid_id(&host) {
        return Err(Failure::new(
            Kind::BadHostId,
            format!(
                "{} names host \"{host}\", which is not a host id",
                manifest.display()
            ),
        )
        .hint(ID_RULE)
        .project(dir)
        .manifest(&manifest));
    }
    Ok(Project {
        host,
        dir: dir.to_path_buf(),
        manifest,
    })
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into(),
    )
}

/// The paths a command's arguments (after the command's name) name, in the order
/// routing tries them: first each argument that is not an option and does not follow
/// one (`--engine <checkout>`'s checkout is not the project), then the rest; each only
/// if it is there, read from `cwd`.
pub fn named_paths(args: &[String], cwd: &Path) -> Vec<PathBuf> {
    let mut first = Vec::new();
    let mut later = Vec::new();
    let mut after_option = false;
    for a in args {
        if a.starts_with('-') && a != "-" {
            after_option = a.starts_with("--") && !a.contains('=');
            continue;
        }
        let path = cwd.join(a);
        let follows = std::mem::take(&mut after_option);
        if a == "-" || !path.exists() {
            continue;
        }
        if follows {
            later.push(path);
        } else {
            first.push(path);
        }
    }
    first.extend(later);
    first
}

/// The first argument that reads as a path (`hosts/toy/examples/counter`, `main.pta`)
/// but isn't there: what a command outside its project most likely meant.
fn missing_path<'a>(args: &'a [String], cwd: &Path) -> Option<&'a str> {
    args.iter()
        .filter(|a| !a.starts_with('-'))
        .find(|a| {
            (a.contains(['/', '\\']) || a.ends_with(".pta") || a.ends_with(".toml"))
                && !cwd.join(a).exists()
        })
        .map(String::as_str)
}

/// The project a command with `args` (after its name) runs on: the first named path
/// that is in one, else the current folder's. A named path in no project stops at the
/// first's error rather than falling back to the current folder, as does any error
/// but "no project".
pub fn route(args: &[String], cwd: &Path, owners: &[Owner]) -> Result<Project, Failure> {
    let paths = named_paths(args, cwd);
    if paths.is_empty() {
        return find_project(cwd, owners).map_err(|e| match missing_path(args, cwd) {
            Some(typed) if e.kind == Kind::NoProject => {
                Failure::new(Kind::Io, format!("{typed}: no such folder or file"))
                    .hint(format!("the current folder is {}", cwd.display()))
            }
            _ => e,
        });
    }
    let mut first_error = None;
    for path in &paths {
        match find_project(path, owners) {
            Ok(p) => return Ok(p),
            Err(e) if e.kind == Kind::NoProject => {
                first_error.get_or_insert(e);
            }
            Err(e) => return Err(e),
        }
    }
    Err(first_error.expect("a path was tried"))
}

#[cfg(test)]
#[path = "../../tests/src/front/route_test.rs"]
mod tests;
