//! `patina new <path> [--name <name>]`: a toy project made at `<path>`, ready to run.
//!
//! It writes `<path>/patina.toml`, naming the project and the toy host, and
//! `<path>/scripts/main.pta`, the toy's template (`hosts/toy/template/main.pta`), a small
//! actor that prints over a few ticks. The project's name is `--name`'s, else the
//! folder's own name, and must be a name the toy takes ([`valid_name`]). A folder that
//! is there and holds anything is refused, so nothing is ever overwritten. It prints
//! the files it made and the command to run next (`docs/hosts.md`, section 6).

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::factory::{failed, shown};

/// The script a new project starts with.
pub const TEMPLATE: &str = include_str!("../../../hosts/toy/template/main.pta");

/// The longest name a toy project may have.
pub const MAX_NAME: usize = 64;

/// What a toy project's name is, for messages.
pub const NAME_RULE: &str = "a toy project's name is a lowercase word: a letter, then letters, digits, `-` and `_`, at most 64 characters";

/// Whether `name` can be a toy project's name: `[a-z][a-z0-9_-]*`, at most
/// [`MAX_NAME`] characters. The name is the mod's id, which the toy names its
/// component by (`target/<name>.wasm`) and another mod's script writes (`-` as `_`).
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= MAX_NAME
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// A name the toy takes made from `name` (`My Game` → `my-game`), if one can be.
pub fn suggested_name(name: &str) -> Option<String> {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    let out = out.trim_start_matches(|c: char| !c.is_ascii_lowercase());
    let out: String = out.chars().take(MAX_NAME).collect();
    let out = out.trim_end_matches('-').to_string();
    valid_name(&out).then_some(out)
}

/// The `patina.toml` of a toy project named `name`.
pub fn manifest(name: &str) -> String {
    format!("[package]\nname = \"{name}\"\nhost = \"{}\"\n", crate::ID)
}

/// `arg` as a person would type it in a shell: quoted when it holds a space or a quote.
fn quoted(arg: &str) -> String {
    if arg.is_empty() || arg.contains([' ', '\t', '"', '\'']) {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_string()
    }
}

/// The name of the folder `path` names: its last part, or, for `.` and the like, the
/// last part of where it is.
fn folder_name(path: &Path) -> Option<String> {
    let full = std::fs::canonicalize(path)
        .ok()
        .or_else(|| std::path::absolute(path).ok())
        .unwrap_or_else(|| path.to_path_buf());
    full.file_name()
        .or_else(|| path.file_name())
        .map(|n| n.to_string_lossy().into_owned())
}

/// `new <path> [--name <name>]`: 0 when the project was made.
pub fn run(args: &[String]) -> Result<i32, String> {
    let mut path: Option<&str> = None;
    let mut name = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--name" => {
                name = Some(
                    it.next()
                        .ok_or("`--name` needs the project's name")?
                        .clone(),
                )
            }
            other if other.starts_with('-') && other.len() > 1 => {
                return Err(format!("`new` doesn't take `{other}`"));
            }
            other if path.is_none() => path = Some(other),
            other => {
                return Err(format!(
                    "`new` doesn't take `{other}`: it makes one project, at one folder"
                ));
            }
        }
    }
    let typed = path
        .ok_or("`new` needs the project's folder: `patina new <folder>`, as `patina new garden`")?;
    let dir = PathBuf::from(typed);
    if dir.is_file() {
        return Err(format!(
            "{}: there is a file there, not a folder: name a new folder for the project",
            shown(&dir)
        ));
    }
    if dir.is_dir() {
        let mut entries = std::fs::read_dir(&dir).map_err(|e| failed(&dir, &e))?;
        if entries.next().is_some() {
            return Err(format!(
                "{} is a folder that already holds files: `new` makes a project only in a new or empty folder, so nothing is overwritten",
                shown(&dir)
            ));
        }
    }
    let name = match name {
        Some(n) if valid_name(&n) => n,
        Some(n) => return Err(format!("\"{n}\" can't be a project's name: {NAME_RULE}")),
        None => {
            let n = folder_name(&dir).unwrap_or_default();
            if !valid_name(&n) {
                let fix = match suggested_name(&n) {
                    Some(s) => format!(
                        "name the project with `--name`, as `patina new {} --name {s}`, or pick a folder named so",
                        quoted(typed)
                    ),
                    None => {
                        "name the project with `--name <name>`, or pick a folder with such a name"
                            .to_string()
                    }
                };
                return Err(format!(
                    "\"{n}\", the folder's name, can't be the project's name: {NAME_RULE}\n  {fix}"
                ));
            }
            n
        }
    };
    let scripts = dir.join("scripts");
    std::fs::create_dir_all(&scripts).map_err(|e| failed(&scripts, &e))?;
    let toml = dir.join("patina.toml");
    let main = scripts.join("main.pta");
    write_new(&toml, &manifest(&name))?;
    write_new(&main, TEMPLATE)?;
    println!("made the toy project \"{name}\" in {}", shown(&dir));
    println!("  {}", shown(&toml));
    println!("  {}", shown(&main));
    println!("next: `patina run {}`", quoted(typed));
    Ok(0)
}

/// Write `text` to `path`, which must not be there yet.
fn write_new(path: &Path, text: &str) -> Result<(), String> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| failed(path, &e))?;
    file.write_all(text.as_bytes())
        .map_err(|e| failed(path, &e))
}
