//! The toy host on the command line: [`patina_cli::HostFactory`] for its program,
//! `patina-toy`, which the front-end `patina` runs for a toy project (so the commands
//! below are typed as `patina …`; `patina-toy …` runs them directly).
//!
//! ```text
//! patina new <path> [--name <name>]
//! patina check [<dir>]
//! patina build [<dir>]
//! patina run [<dir>] [<entry>] [--ticks <n>] [--fresh]
//! patina interface check <file> [--mod <id>]
//! patina lsp
//! ```
//!
//! `<dir>` is the project: the nearest folder at or above it with a `patina.toml`, so a
//! project's `scripts/` folder, or one of its scripts, names it too. With no `<dir>`
//! the project is the one around the current folder. For `run`, a first argument is
//! `<dir>` when it is a file or folder that is there, or a path with a `/` or `\`;
//! anything else is the `<entry>` (`patina run Counter.total` inside the project).
//!
//! A toy project is a folder whose `patina.toml` names the host:
//!
//! ```toml
//! [package]
//! name = "counter"
//! host = "toy"
//! ```
//!
//! and whose scripts are every `.pta` under `scripts/`. The name is the mod's id: a
//! lowercase word ([`crate::new::valid_name`]). `new` makes one ([`crate::new`]): the
//! manifest and `scripts/main.pta`, in a new or empty folder. `check` checks them; `build`
//! writes the component to `target/<name>.wasm`; `run` builds, then runs the core
//! module on wasmi as the toy host does ([`crate::run`]): every actor's `on start`,
//! `--ticks` ticks (3 unless named), then `<entry>`, printing what the run printed,
//! the entry's answer and the store. The store is kept in `target/store.txt`
//! between runs, so a `saved` var carries on; `--fresh` starts from an empty one.
//!
//! `interface check` reads an interface file another toolchain wrote as a toy mod that
//! depends on it would ([`patina_db::check_interface`]), and prints what is wrong with
//! it; the mod's id is `--mod`'s, else the file's name without its extension.
//!
//! `lsp` serves the language server on stdin and stdout, for an editor to start
//! ([`crate::lsp`]): each open file's project is the nearest folder above it with a
//! `patina.toml`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use patina_cli::HostFactory;

use crate::ToyHost;
use crate::build::{Built, build, render};
use crate::run::{self, Plan, Schedule};

/// The commands, as the usage line lists them.
const USAGE: &str = "new <path> [--name <name>]\ncheck [<dir>]\nbuild [<dir>]\nrun [<dir>] [<entry>] [--ticks <n>] [--fresh] [--fire \"<tick> <event> <values>\"]\ninterface check <file> [--mod <id>]\nlsp";

/// How many ticks `run` runs unless `--ticks` says.
const TICKS: u32 = 3;

/// A toy project, read.
struct Project {
    dir: PathBuf,
    name: String,
    /// Each script by its path in the project (`scripts/main.pta`), and its text.
    scripts: Vec<(String, String)>,
}

/// `[package]`'s value of `key` in a `patina.toml`: a `key = "value"` line.
pub(crate) fn package_value(text: &str, key: &str) -> Option<String> {
    let mut in_package = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if in_package && k.trim() == key {
            return Some(v.trim().trim_matches('"').to_string());
        }
    }
    None
}

/// What `patina run` shows for its entry `entry` (`Bakery.report`) in place of its
/// `= <int>` line, when the body gives back something other than an int: nothing for
/// one that gives nothing (a handler), else a line that says what it gave and how
/// to see it. None for one that gives an int, whose `= <int>` line stands.
fn answer_note(units: &[patina_sema::UnitSig], entry: &str) -> Option<Option<String>> {
    use patina_sema::Ty;
    let f = units
        .iter()
        .flat_map(|u| u.fns.iter())
        .find(|f| f.qualified == entry && f.of_handler.is_none());
    let Some(f) = f else {
        // A handler gives nothing back.
        return Some(None);
    };
    let what = match f.ret {
        Ty::Int => return None,
        Ty::Unit => return Some(None),
        Ty::Str => "a string",
        Ty::Text => "a text",
        Ty::Bool => "a bool",
        Ty::Float => "a float",
        _ => "a value",
    };
    let call = format!("{}()", f.name);
    let see = if matches!(f.ret, Ty::Bool) {
        format!("print what it says, as in `print(if {call} {{ \"yes\" }} else {{ \"no\" }})`")
    } else {
        format!("print it from the script: `print(\"{{{call}}}\")`")
    };
    Some(Some(format!(
        "{entry} gave back {what}, and `patina run` shows only an int a function gives back: to see it, {see}"
    )))
}

/// A path as the toy's messages show it: with `/` between its parts on every
/// system, so a folder the reader typed and a file the toy added to it read alike.
pub(crate) fn shown(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// Why a file or folder couldn't be read or written, in plain words: the path, then
/// "no such folder or file" for one that isn't there, without the system's own
/// error number.
pub(crate) fn failed(path: &Path, e: &std::io::Error) -> String {
    let why = match e.kind() {
        std::io::ErrorKind::NotFound => "no such folder or file".to_string(),
        std::io::ErrorKind::PermissionDenied => "not allowed to read or write it".to_string(),
        _ => {
            let text = e.to_string();
            match text.rfind(" (os error ") {
                Some(at) => text[..at].to_string(),
                None => text,
            }
        }
    };
    format!("{}: {why}", shown(path))
}

/// Every `.pta` under `dir`, by its path from `root`, in order.
fn scripts(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) -> Result<(), String> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| failed(dir, &e))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            // A hidden folder is a tool's own (`.history`): the editor passes it over too.
            let hidden = p
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'));
            if !hidden {
                scripts(root, &p, out)?;
            }
        } else if p.extension().is_some_and(|x| x == "pta") {
            let text = std::fs::read_to_string(&p).map_err(|e| failed(&p, &e))?;
            let rel = p.strip_prefix(root).unwrap_or(&p);
            let rel: Vec<String> = rel
                .iter()
                .map(|c| c.to_string_lossy().into_owned())
                .collect();
            out.push((rel.join("/"), text));
        }
    }
    Ok(())
}

impl Project {
    fn read(dir: &Path) -> Result<Project, String> {
        let manifest = dir.join("patina.toml");
        let text = std::fs::read_to_string(&manifest).map_err(|e| failed(&manifest, &e))?;
        let name = package_value(&text, "name")
            .ok_or_else(|| format!("{}: `[package]` names no `name`", shown(&manifest)))?;
        if !crate::new::valid_name(&name) {
            let fix = crate::new::suggested_name(&name)
                .map(|s| format!(": `name = \"{s}\"`, say"))
                .unwrap_or_default();
            return Err(format!(
                "{}: \"{name}\" can't be the project's name: {}; rename it{fix}",
                shown(&manifest),
                crate::new::NAME_RULE
            ));
        }
        let mut found = Vec::new();
        let at = dir.join("scripts");
        if at.is_dir() {
            scripts(dir, &at, &mut found)?;
        }
        if found.is_empty() {
            return Err(format!("{}: no scripts under `scripts/`", shown(dir)));
        }
        Ok(Project {
            dir: dir.to_path_buf(),
            name,
            scripts: found,
        })
    }

    /// The project built, or its diagnostics printed.
    fn build(&self) -> Option<Built> {
        let text = |path: &str| {
            self.scripts
                .iter()
                .find(|(p, _)| p == path)
                .map(|(_, t)| t.as_str())
        };
        match build(&self.name, &self.scripts) {
            Ok(b) => {
                for d in &b.warnings {
                    eprintln!("{}", render(d, text));
                }
                Some(b)
            }
            Err(ds) => {
                for d in &ds {
                    eprintln!("{}", render(d, text));
                }
                None
            }
        }
    }

    /// `check`, `build` or `run` of a project whose one script is written as
    /// several mods (`// mod lamps`, the conformance/mods format): each mod built
    /// against the interfaces of those it uses, each component written to
    /// `target/<mod>.wasm`, or the mods run together as `plan` says, a body named by
    /// its mod (`door::Door.total`).
    fn mods_command(&self, cmd: &str, text: &str, plan: &Plan, fresh: bool) -> Result<i32, String> {
        let render = |t: &str, d: &[patina_sema::Diagnostic]| {
            let errors: Vec<_> = d.iter().filter(|d| d.is_error()).cloned().collect();
            patina_interp::front::render(t, &errors)
        };
        match cmd {
            "check" | "build" => {
                let specs = crate::mods::parse(text)?;
                let built = match crate::mods::build_all(&specs, &render) {
                    Ok(b) => b,
                    Err(why) => {
                        eprintln!("{why}");
                        return Ok(1);
                    }
                };
                if cmd == "build" {
                    let target = self.dir.join("target");
                    std::fs::create_dir_all(&target).map_err(|e| failed(&target, &e))?;
                    for (spec, b) in specs.iter().zip(&built) {
                        let out = target.join(format!("{}.wasm", spec.id));
                        std::fs::write(&out, &b.linked.component).map_err(|e| failed(&out, &e))?;
                    }
                }
                let n = specs.len();
                let done = if cmd == "build" { "built" } else { "checked" };
                println!("{}: {n} mods {done}", self.name);
                Ok(0)
            }
            _ => {
                let store = if fresh { BTreeMap::new() } else { self.store() };
                let t = crate::mods::run_together(text, plan, store, &render)?;
                print!("{}", t.render());
                self.keep(&t.store)?;
                Ok(i32::from(!t.faults.is_empty()))
            }
        }
    }

    fn store_path(&self) -> PathBuf {
        self.dir.join("target/store.txt")
    }

    /// The store a run starts from: `key = value` lines ([`crate::run::store::read`]).
    fn store(&self) -> crate::run::store::Store {
        let text = std::fs::read_to_string(self.store_path()).unwrap_or_default();
        crate::run::store::read(&text)
    }

    fn keep(&self, store: &crate::run::store::Store) -> Result<(), String> {
        let text = crate::run::store::write(store);
        let path = self.store_path();
        let target = self.dir.join("target");
        std::fs::create_dir_all(&target).map_err(|e| failed(&target, &e))?;
        std::fs::write(&path, text).map_err(|e| failed(&path, &e))
    }
}

/// Whether `run`'s first argument `arg` is the project rather than the entry: a file
/// or folder that is there, or a path (`/` or `\\` in it). An entry is a name
/// (`Counter.total`).
fn names_a_path(arg: &str) -> bool {
    arg.contains(['/', '\\']) || Path::new(arg).exists()
}

/// The folder of the project `named` is in: `named` itself when it holds a
/// `patina.toml` (or isn't there, which reading it then says), else the nearest folder
/// above it that holds one. With nothing named, the current folder's project.
fn project_dir(named: Option<PathBuf>) -> Result<PathBuf, String> {
    let start = match named {
        Some(p) if p.join("patina.toml").is_file() || !p.exists() => return Ok(p),
        Some(p) => p,
        None => {
            std::env::current_dir().map_err(|e| format!("the current folder can't be read: {e}"))?
        }
    };
    let start = std::path::absolute(&start).unwrap_or(start);
    start
        .ancestors()
        .find(|d| d.join("patina.toml").is_file())
        .map(Path::to_path_buf)
        .ok_or_else(|| {
            format!(
                "no toy project in {} or any folder above it: name a project's folder, or run this inside one (a folder with a `patina.toml`)",
                shown(&start)
            )
        })
}

impl ToyHost {
    /// `interface check <file> [--mod <id>]`: 0 when the interface reads clean, 1
    /// when it has errors (each printed).
    fn interface_command(self, args: &[String]) -> Result<i32, String> {
        let (sub, rest) = args
            .split_first()
            .ok_or("`interface` needs a command: `interface check <file>`")?;
        if sub != "check" {
            return Err(format!("`interface` has no command `{sub}`: it has check"));
        }
        let mut file = None;
        let mut module = None;
        let mut it = rest.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--mod" => module = Some(it.next().ok_or("`--mod` needs a mod's id")?.clone()),
                other if file.is_none() => file = Some(PathBuf::from(other)),
                other => return Err(format!("`interface check` doesn't take `{other}`")),
            }
        }
        let file = file.ok_or("`interface check` needs an interface file")?;
        let data = std::fs::read(&file).map_err(|e| failed(&file, &e))?;
        let module = module.unwrap_or_else(|| {
            file.file_stem()
                .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
        });
        if !crate::mods::is_mod_id(&module) {
            return Err(format!(
                "`{module}` can't be a mod's id, which is letters, digits, `_` and `-`: name the mod with `--mod`"
            ));
        }
        let path = file.to_string_lossy().replace('\\', "/");
        let diags = patina_db::check_interface(self.backend(), &path, &module, &data);
        let text = String::from_utf8_lossy(&data);
        for d in &diags {
            eprintln!("{}", render(d, |f| (f == path).then_some(&*text)));
        }
        let errors = diags.iter().filter(|d| d.is_error()).count();
        if errors == 0 {
            println!("{path}: the interface of `{module}` reads clean");
        }
        Ok(i32::from(errors > 0))
    }

    fn run_command(self, cmd: &str, args: &[String]) -> Result<i32, String> {
        let mut dir = None;
        let mut entry = None;
        let mut ticks = TICKS;
        let mut fresh = false;
        let mut fires = Vec::new();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--ticks" if cmd == "run" => {
                    let n = it.next().ok_or("`--ticks` needs a count")?;
                    ticks = n
                        .parse()
                        .map_err(|_| format!("`--ticks {n}` is no count"))?;
                }
                "--fresh" if cmd == "run" => fresh = true,
                "--fire" if cmd == "run" => {
                    let f = it
                        .next()
                        .ok_or("`--fire` needs a tick, an event and its values")?;
                    let plan = Plan::of_script(&format!("// run: fire {f}"))?;
                    fires.extend(plan.fires);
                }
                other
                    if dir.is_none()
                        && entry.is_none()
                        && (cmd != "run" || names_a_path(other)) =>
                {
                    dir = Some(PathBuf::from(other));
                }
                other if cmd == "run" && entry.is_none() => entry = Some(other.to_string()),
                other => return Err(format!("`{cmd}` doesn't take `{other}`")),
            }
        }
        let project = Project::read(&project_dir(dir)?)?;
        if let [(_, text)] = project.scripts.as_slice()
            && crate::mods::written_as_mods(text)
        {
            let plan = Plan {
                ticks,
                call: entry,
                fires,
                ..Plan::default()
            };
            return project.mods_command(cmd, text, &plan, fresh);
        }
        let Some(built) = project.build() else {
            return Ok(1);
        };
        match cmd {
            "check" => {
                let n = project.scripts.len();
                let s = if n == 1 { "" } else { "s" };
                println!("{}: {n} script{s} checked", project.name);
                Ok(0)
            }
            "build" => {
                let out = project
                    .dir
                    .join("target")
                    .join(format!("{}.wasm", project.name));
                let target = project.dir.join("target");
                std::fs::create_dir_all(&target).map_err(|e| failed(&target, &e))?;
                std::fs::write(&out, &built.linked.component).map_err(|e| failed(&out, &e))?;
                println!(
                    "{}: built {} ({} bytes)",
                    project.name,
                    shown(&out),
                    built.linked.component.len()
                );
                Ok(0)
            }
            _ => {
                let store = if fresh {
                    BTreeMap::new()
                } else {
                    project.store()
                };
                let schedule = Schedule::of(&built.units)?;
                let plan = Plan {
                    ticks,
                    call: entry,
                    fires,
                    ..Plan::default()
                };
                let table = patina_link::generic::GenericLinked::of(&built.linked)
                    .map(|g| g.calls.clone())
                    .unwrap_or_default();
                let mut tier = run::wasm::Wasm::new(&built.linked.core, table, store)?;
                let mut t = run::drive(&mut tier, &schedule, &plan)?;
                // The toy's run gives back an `int`: what any other body gives is
                // said in words, not as the 0 the run gave for it.
                let note = plan
                    .call
                    .as_deref()
                    .and_then(|entry| answer_note(&built.units, entry));
                if note.is_some() {
                    t.answer = None;
                }
                print!("{}", t.render());
                if let Some(Some(note)) = note.filter(|_| t.faults.is_empty()) {
                    println!("{note}");
                }
                project.keep(&t.store)?;
                Ok(if !t.faults.is_empty() { 1 } else { 0 })
            }
        }
    }
}

impl HostFactory for ToyHost {
    fn id(&self) -> &str {
        crate::ID
    }

    fn claims(&self, dir: &Path) -> bool {
        std::fs::read_to_string(dir.join("patina.toml"))
            .ok()
            .and_then(|t| package_value(&t, "host"))
            .is_some_and(|h| h == crate::ID)
    }

    fn usage(&self) -> String {
        format!("{USAGE}\n")
    }

    fn version(&self) -> String {
        format!(
            "host toy (contract {}, `toy:host@0.1.0`)\n",
            self.bundle().description.contract_version
        )
    }

    fn run(&self, cmd: &str, args: &[String]) -> Result<i32, String> {
        match cmd {
            "new" => crate::new::run(args),
            "check" | "build" | "run" => self.run_command(cmd, args),
            "interface" => self.interface_command(args),
            "lsp" => crate::lsp::run(args),
            other => Err(format!(
                "the toy host has no command `{other}`: it has new, check, build, run, interface and lsp"
            )),
        }
    }
}
