//! The front-end: the `patina` a person types, whichever hosts they have.
//!
//! It works out the host of the project a command names and runs that host's own
//! program, `patina-<id>`, with the command line unchanged but for `--host`, which it
//! takes out. The routing:
//!
//! - **Which host** ([`route`]): `--host <id>` if given; else the nearest folder at or
//!   above the path the command names (or the current folder) that holds a manifest.
//!   A manifest a known host owns (Manifold's `mod.toml`) is that host's; `patina.toml`
//!   is the host its `[package] host` names, and naming none is an error.
//! - **Which program** ([`find`]): a link (`patina hosts link`), else a sibling of this
//!   program, else `patina-<id>` on `PATH`.
//! - **Is it a host** ([`describe`]): the program's answer to `--describe`, cached
//!   until it is rebuilt, names the protocol it speaks, its id and its manifests.
//! - **Run it** ([`launch`]): `exec` on Unix; on Windows, start it, leave Ctrl+C to
//!   it, and give back its exit code.
//!
//! - **A new project** ([`Front::new_project`]): `patina new <path>` has no project to
//!   route by, so the host is `--host`'s, else the only one installed (a link, a
//!   sibling, or a `patina-<id>` on `PATH` that answers `--describe`); its program
//!   must list `new` in its usage.
//!
//! Its own commands are `fmt` (which needs no host), `--version`, `hosts [--json]`,
//! `hosts link`/`unlink`, `which` and `help`. `docs/hosts.md`, section 6, is the
//! protocol a host's program speaks.

pub mod describe;
pub mod find;
pub mod launch;
pub mod route;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use describe::{CACHE_FILE, Cache, Describe};
use find::{LINKS_FILE, Places, Program, cache_dir, config_dir};
use route::{ID_RULE, Owner, Project, valid_id};

/// The front-end's version: a release's (`PATINA_RELEASE_VERSION` when it was built),
/// else the workspace's.
pub fn version() -> &'static str {
    option_env!("PATINA_RELEASE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// How deep one dispatch may run another (a host's program that runs `patina`, which
/// runs a host's program, …) before it is taken for a loop.
const MAX_DEPTH: usize = 8;

/// What kind of failure: `which --json`'s `kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The command line is wrong.
    Usage,
    /// No manifest at or above the path.
    NoProject,
    /// A `patina.toml` names no host.
    NoHostNamed,
    /// A host id that is not one: in `patina.toml`, `--host` or `hosts link`.
    BadHostId,
    /// A folder holds manifests of several hosts.
    Ambiguous,
    /// No program for the host.
    NotInstalled,
    /// A link names a file that is gone.
    BrokenLink,
    /// The program found does not answer as a host.
    NotAHost,
    /// The host has no such command: `patina new` on a host whose usage lists no `new`.
    NoCommand,
    /// The program speaks a protocol this front-end doesn't.
    Protocol,
    /// A dispatch that would run the front-end again.
    Loop,
    /// The links file can't be read.
    Config,
    /// A file or program couldn't be read or started.
    Io,
}

impl Kind {
    /// As `which --json` says it.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Usage => "usage",
            Kind::NoProject => "no-project",
            Kind::NoHostNamed => "no-host-named",
            Kind::BadHostId => "bad-host-id",
            Kind::Ambiguous => "ambiguous",
            Kind::NotInstalled => "not-installed",
            Kind::BrokenLink => "broken-link",
            Kind::NotAHost => "not-a-host",
            Kind::NoCommand => "no-command",
            Kind::Protocol => "protocol",
            Kind::Loop => "loop",
            Kind::Config => "config",
            Kind::Io => "io",
        }
    }
}

/// Why the front-end couldn't do what it was asked: a message, what to do about it,
/// and what it had worked out, for an editor to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub kind: Kind,
    pub message: String,
    pub hint: Option<String>,
    pub about: Box<About>,
}

/// What a failure had worked out before it failed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub host: Option<String>,
    pub project: Option<PathBuf>,
    pub manifest: Option<PathBuf>,
    /// Hosts that couldn't be asked what they own, which may be why none was found.
    pub notes: Vec<String>,
}

impl Failure {
    pub fn new(kind: Kind, message: impl Into<String>) -> Failure {
        Failure {
            kind,
            message: message.into(),
            hint: None,
            about: Box::default(),
        }
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Failure {
        self.hint = Some(hint.into());
        self
    }

    pub fn host(mut self, id: &str) -> Failure {
        self.about.host = Some(id.into());
        self
    }

    pub fn project(mut self, dir: &Path) -> Failure {
        self.about.project = Some(dir.into());
        self
    }

    pub fn manifest(mut self, file: &Path) -> Failure {
        self.about.manifest = Some(file.into());
        self
    }

    /// As the terminal shows it: `patina: <message>`, then the hint and notes indented.
    pub fn render(&self) -> String {
        let mut out = format!("patina: {}\n", self.message);
        if let Some(hint) = &self.hint {
            out.push_str(&format!("  {hint}\n"));
        }
        for note in &self.about.notes {
            out.push_str(&format!("  {note}\n"));
        }
        out
    }

    /// As `which --json` prints it.
    pub fn to_json(&self) -> Value {
        json!({
            "error": self.message,
            "kind": self.kind.as_str(),
            "hint": self.hint,
            "host": self.about.host,
            "project": self.about.project.as_deref().map(shown),
            "manifest": self.about.manifest.as_deref().map(shown),
            "notes": self.about.notes,
        })
    }
}

/// `arg` as a person would type it in a shell: quoted when it holds a space or a quote.
fn quoted(arg: &str) -> String {
    if arg.is_empty() || arg.contains([' ', '\t', '"', '\'']) {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_string()
    }
}

/// A path as messages and JSON show it.
fn shown(path: &Path) -> String {
    path.display().to_string()
}

/// What `which` answers: the host for a path, its program, and the project that
/// decided (none when `--host` named a host and no project of its is there).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Which {
    pub host: String,
    pub program: Program,
    pub project: Option<Project>,
}

impl Which {
    /// As `which --json` prints it.
    pub fn to_json(&self) -> Value {
        json!({
            "host": self.host,
            "program": shown(&self.program.path),
            "project": self.project.as_ref().map(|p| shown(&p.dir)),
            "manifest": self.project.as_ref().map(|p| shown(&p.manifest)),
            "found": self.program.found.as_str(),
        })
    }
}

const USAGE: &str = "\
usage: patina <command> [<path>] [args]       the command, on the host of the project at <path>
                                              (else the current folder)
       patina --host <id> <command> [args]    the command, on host <id>
       patina new <path> [--host <id>]        a new project at <path>, for host <id>
                                              (else the only host installed)
       patina fmt [--check] [paths]           format; needs no host
       patina --version                       this patina's version, then each host's
       patina hosts [--json]                  the hosts patina can find
       patina hosts link <id> <path>          run <path> for host <id> (a development build)
       patina hosts unlink <id>
       patina which [<path>] [--json]         the host, program and project for <path>
       patina help
";

/// Run the front-end on the process's command line: its exit code, or the host's.
pub fn main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(args) {
        Ok(code) => code,
        Err(f) => {
            eprint!("{}", f.render());
            2
        }
    }
}

fn run(mut args: Vec<String>) -> Result<i32, Failure> {
    refuse_loop()?;
    match args.first().map(String::as_str) {
        Some("--describe") => {
            return Err(Failure::new(
                Kind::NotAHost,
                "this is the patina front-end, not a host's program",
            )
            .hint("a host's program is named patina-<id>; `patina hosts` lists them"));
        }
        Some("fmt") => return Ok(fmt(&args[1..])),
        _ => {}
    }
    let named = crate::take_host(&mut args).map_err(|e| Failure::new(Kind::Usage, e))?;
    if let Some(id) = &named
        && !valid_id(id)
    {
        return Err(
            Failure::new(Kind::BadHostId, format!("`--host {id}`: not a host id")).hint(ID_RULE),
        );
    }
    let mut front = Front::load()?;
    let result = match args.first().map(String::as_str) {
        None => {
            eprint!("{USAGE}");
            Ok(2)
        }
        Some("help" | "--help" | "-h") => Ok(front.help()),
        Some("--version" | "-V" | "version") => Ok(front.version()),
        Some("fmt") => Ok(fmt(&args[1..])),
        Some("hosts") => front.hosts(&args[1..]),
        Some("which") => front.which(named.as_deref(), &args[1..]),
        Some("new") => front.new_project(named.as_deref(), &args),
        Some(_) => front.dispatch(named.as_deref(), &args),
    };
    front.cache.save();
    result
}

/// `patina fmt`, on a thread with the compiler's stack.
fn fmt(args: &[String]) -> i32 {
    let done = std::thread::scope(|s| {
        std::thread::Builder::new()
            .name("patina".into())
            .stack_size(patina_syntax::COMPILER_STACK)
            .spawn_scoped(s, || {
                let (mut out, mut err) = (std::io::stdout().lock(), std::io::stderr().lock());
                crate::fmt::run(args, &mut out, &mut err)
            })
            .expect("a thread to format on")
            .join()
    });
    done.unwrap_or(101)
}

/// Refuse to run as a host's program: a dispatched run (`PATINA_DISPATCH` set) of a
/// program not named `patina` is a copy of the front-end installed as `patina-<id>`,
/// which would run itself again.
fn refuse_loop() -> Result<(), Failure> {
    let Some(chain) = std::env::var("PATINA_DISPATCH")
        .ok()
        .filter(|c| !c.is_empty())
    else {
        return Ok(());
    };
    let exe = std::env::current_exe().unwrap_or_default();
    let name = exe
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if name == "patina" {
        return Ok(());
    }
    let id = chain.rsplit(',').next().unwrap_or(&chain).to_string();
    Err(Failure::new(
        Kind::Loop,
        format!(
            "this is the patina front-end, run as the \"{id}\" host's program ({})",
            exe.display()
        ),
    )
    .hint(format!(
        "that file is a copy of patina, not the host: reinstall the host, or link its own program with `patina hosts link {id} <path>`"
    ))
    .host(&id))
}

/// What the front-end works with: where programs are, the links file, the describe
/// cache, and its own path.
struct Front {
    places: Places,
    links_file: Option<PathBuf>,
    cache: Cache,
    exe: Option<PathBuf>,
}

impl Front {
    fn load() -> Result<Front, Failure> {
        let links_file = config_dir().map(|d| d.join(LINKS_FILE));
        let links = match &links_file {
            Some(file) => read_links(file)?,
            None => BTreeMap::new(),
        };
        Ok(Front {
            places: Places::from_env(links),
            links_file,
            cache: Cache::load(cache_dir().map(|d| d.join(CACHE_FILE))),
            exe: std::env::current_exe().ok(),
        })
    }

    /// Whether `path` is this program itself.
    fn is_front(&self, path: &Path) -> bool {
        let Some(exe) = &self.exe else {
            return false;
        };
        match (std::fs::canonicalize(path), std::fs::canonicalize(exe)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }

    /// What the program `p` says of itself.
    fn describe(&mut self, path: &Path) -> Result<Describe, String> {
        if self.is_front(path) {
            return Err("it is this patina, the front-end, not a host's program".into());
        }
        self.cache.describe(path)
    }

    /// The known hosts (links and siblings) and what each says of itself.
    fn known(&mut self) -> Vec<(Program, Result<Describe, String>)> {
        self.places
            .known()
            .into_iter()
            .map(|p| {
                let d = self.describe(&p.path);
                (p, d)
            })
            .collect()
    }

    /// The manifests the known hosts own, and a note for each that couldn't say.
    fn owners(&mut self) -> (Vec<(String, Vec<String>)>, Vec<String>) {
        let mut owners = Vec::new();
        let mut notes = Vec::new();
        for (p, d) in self.known() {
            match d {
                Ok(d) if d.check(&p.id, &p.path).is_ok() => owners.push((p.id, d.manifests)),
                Ok(_) => notes.push(format!(
                    "{} ({}) was left out: it is not a host this patina can run",
                    p.path.display(),
                    p.found.as_str()
                )),
                Err(why) => notes.push(format!(
                    "{} ({}) was left out: {why}",
                    p.path.display(),
                    p.found.as_str()
                )),
            }
        }
        (owners, notes)
    }

    /// The project `args` (after the command's name) run on.
    fn route(&mut self, args: &[String], cwd: &Path) -> Result<Project, Failure> {
        let (owners, notes) = self.owners();
        let owners: Vec<Owner> = owners
            .iter()
            .map(|(id, manifests)| Owner { id, manifests })
            .collect();
        route::route(args, cwd, &owners).map_err(|mut f| {
            if f.kind == Kind::NoProject {
                f.about.notes = notes;
            }
            f
        })
    }

    /// Host `id`'s program, asked what it is: it must be a host this front-end can
    /// run. `project`, when routing found one, goes into a failure.
    fn resolve(
        &mut self,
        id: &str,
        project: Option<&Project>,
    ) -> Result<(Program, Describe), Failure> {
        let with_project = |mut f: Failure| {
            if let Some(p) = project {
                f.about.project = Some(p.dir.clone());
                f.about.manifest = Some(p.manifest.clone());
            }
            f
        };
        let program = self
            .places
            .program(id)
            .map_err(with_project)?
            .ok_or_else(|| with_project(not_installed(id, project.is_some())))?;
        let d = self.describe(&program.path).map_err(|why| {
            with_project(
                Failure::new(
                    Kind::NotAHost,
                    format!(
                        "{} ({}) is not a patina host: {why}",
                        program.path.display(),
                        program.found.as_str()
                    ),
                )
                .hint(format!(
                    "a host's program answers `--describe` (one built on patina_cli::main_with does); rebuild it, or link another with `patina hosts link {id} <path>`"
                ))
                .host(id),
            )
        })?;
        d.check(id, &program.path).map_err(with_project)?;
        Ok((program, d))
    }

    /// Run `args` (the command and its arguments) on its host's program.
    fn dispatch(&mut self, named: Option<&str>, args: &[String]) -> Result<i32, Failure> {
        let (id, project) = match named {
            Some(id) => (id.to_string(), None),
            None => {
                let cwd = current_dir()?;
                let p = self.route(&args[1..], &cwd)?;
                (p.host.clone(), Some(p))
            }
        };
        let (program, _) = self.resolve(&id, project.as_ref())?;
        self.exec(&id, &program, args)
    }

    /// Run `args` on host `id`'s program `program`, in the front-end's place.
    fn exec(&mut self, id: &str, program: &Program, args: &[String]) -> Result<i32, Failure> {
        if self.is_front(&program.path) {
            return Err(Failure::new(
                Kind::Loop,
                format!(
                    "the \"{id}\" host's program is this patina itself ({})",
                    program.path.display()
                ),
            )
            .hint(format!(
                "link the host's own program with `patina hosts link {id} <path>`"
            ))
            .host(id));
        }
        let chain = match std::env::var("PATINA_DISPATCH") {
            Ok(c) if !c.is_empty() => format!("{c},{id}"),
            _ => id.to_string(),
        };
        if chain.split(',').count() > MAX_DEPTH {
            return Err(Failure::new(
                Kind::Loop,
                format!("patina ran a host's program {MAX_DEPTH} deep ({chain})"),
            )
            .hint("a host's program runs patina, which runs it again")
            .host(id));
        }
        // On Unix the program takes this process's place: keep what was learned first.
        self.cache.save();
        launch::launch(launch::command(&program.path, args, &chain), &program.path)
    }

    /// `patina new <path> [args]` (`args` from `new` on, `--host` taken out): the
    /// project made by host `named`, else by the only host installed, which must list
    /// `new` in its usage.
    fn new_project(&mut self, named: Option<&str>, args: &[String]) -> Result<i32, Failure> {
        // The path: the first argument that is no option, nor follows one (`--name x`).
        let rest = &args[1..];
        let loose = |i: usize| !rest[i].starts_with('-');
        let after_option =
            |i: usize| i > 0 && rest[i - 1].starts_with("--") && !rest[i - 1].contains('=');
        let at = (0..rest.len())
            .find(|&i| loose(i) && !after_option(i))
            .or_else(|| (0..rest.len()).find(|&i| loose(i)));
        let Some(path) = at.map(|i| &rest[i]) else {
            return Err(
                Failure::new(Kind::Usage, "usage: patina new <path> [--host <id>]").hint(
                    "makes a project folder at <path> for a host; `patina hosts` lists the hosts",
                ),
            );
        };
        let id = match named {
            Some(id) => id.to_string(),
            None => self.only_host(path)?,
        };
        let (program, d) = self.resolve(&id, None)?;
        if !d.makes_projects() {
            return Err(Failure::new(
                Kind::NoCommand,
                format!(
                    "the \"{id}\" host can't make projects: its program ({}) has no `new` command",
                    program.path.display()
                ),
            )
            .hint(format!(
                "update the \"{id}\" host, or make the project's folder and manifest by hand"
            ))
            .host(&id));
        }
        self.exec(&id, &program, args)
    }

    /// Every host installed that this front-end can run: the links, the siblings and
    /// each `patina-<id>` on `PATH` that answers `--describe`, with what each says of
    /// itself; and a note for each program found that isn't one.
    fn installed(&mut self) -> (Vec<(Program, Describe)>, Vec<String>) {
        let mut hosts = Vec::new();
        let mut notes = Vec::new();
        for p in self.places.all() {
            match self.describe(&p.path) {
                Ok(d) => match d.check(&p.id, &p.path) {
                    Ok(()) => hosts.push((p, d)),
                    Err(f) => notes.push(format!(
                        "{} ({}) was left out: {}",
                        p.path.display(),
                        p.found.as_str(),
                        f.message
                    )),
                },
                Err(why) => notes.push(format!(
                    "{} ({}) was left out: {why}",
                    p.path.display(),
                    p.found.as_str()
                )),
            }
        }
        (hosts, notes)
    }

    /// The host `patina new <path>` runs on when `--host` names none: the only one
    /// installed.
    fn only_host(&mut self, path: &str) -> Result<String, Failure> {
        let (hosts, notes) = self.installed();
        match hosts.as_slice() {
            [(only, _)] => Ok(only.id.clone()),
            [] => {
                let mut f = Failure::new(Kind::NotInstalled, "no patina host is installed to make the project")
                    .hint("install one (for the toy: `cargo install --path crates/patina-toy` in a patina-lang checkout), or name a built one with `patina hosts link <id> <path>`");
                f.about.notes = notes;
                Err(f)
            }
            several => {
                let list: Vec<String> = several
                    .iter()
                    .map(|(p, d)| {
                        let can = if d.makes_projects() {
                            ""
                        } else {
                            ", can't make projects"
                        };
                        format!("{} ({}{can})", p.id, p.found.as_str())
                    })
                    .collect();
                let first = several
                    .iter()
                    .find(|(_, d)| d.makes_projects())
                    .map_or("<id>", |(p, _)| p.id.as_str());
                Err(Failure::new(
                    Kind::Usage,
                    format!(
                        "several hosts are installed ({}): which is the project for?",
                        list.join(", ")
                    ),
                )
                .hint(format!(
                    "pick one with `--host <id>`, as `patina new {} --host {first}`",
                    quoted(path)
                )))
            }
        }
    }

    /// `patina which [<path>] [--json]`.
    fn which(&mut self, named: Option<&str>, args: &[String]) -> Result<i32, Failure> {
        let json = args.iter().any(|a| a == "--json");
        let rest: Vec<&String> = args.iter().filter(|a| *a != "--json").collect();
        let answer = self.which_answer(named, &rest);
        match (answer, json) {
            (Ok(w), true) => println!("{}", w.to_json()),
            (Ok(w), false) => {
                println!("host      {}", w.host);
                println!(
                    "program   {} ({})",
                    w.program.path.display(),
                    w.program.found.as_str()
                );
                if let Some(p) = &w.project {
                    println!("project   {}", p.dir.display());
                    println!("manifest  {}", p.manifest.display());
                }
            }
            (Err(f), true) => {
                println!("{}", f.to_json());
                return Ok(2);
            }
            (Err(f), false) => return Err(f),
        }
        Ok(0)
    }

    fn which_answer(&mut self, named: Option<&str>, args: &[&String]) -> Result<Which, Failure> {
        let cwd = current_dir()?;
        let path = match args {
            [] => cwd.clone(),
            [one] if !one.starts_with('-') => {
                let path = cwd.join(one);
                if !path.exists() {
                    return Err(Failure::new(
                        Kind::Io,
                        format!("{}: no such folder or file", path.display()),
                    ));
                }
                path
            }
            _ => {
                return Err(Failure::new(
                    Kind::Usage,
                    "usage: patina which [<path>] [--json]",
                ));
            }
        };
        let (host, project) = match named {
            Some(id) => {
                let (owners, _) = self.owners();
                let owners: Vec<Owner> = owners
                    .iter()
                    .map(|(id, manifests)| Owner { id, manifests })
                    .collect();
                let project = route::find_project(&path, &owners)
                    .ok()
                    .filter(|p| p.host == id);
                (id.to_string(), project)
            }
            None => {
                let p = self.route(&[path.to_string_lossy().into_owned()], &cwd)?;
                (p.host.clone(), Some(p))
            }
        };
        let (program, _) = self.resolve(&host, project.as_ref())?;
        Ok(Which {
            host,
            program,
            project,
        })
    }

    /// `patina hosts …`.
    fn hosts(&mut self, args: &[String]) -> Result<i32, Failure> {
        match args {
            [] => Ok(self.list()),
            [json] if json == "--json" => Ok(self.list_json()),
            [link, id, path] if link == "link" => self.link(id, path),
            [unlink, id] if unlink == "unlink" => self.unlink(id),
            _ => Err(Failure::new(
                Kind::Usage,
                "usage: patina hosts [--json | link <id> <path> | unlink <id>]",
            )),
        }
    }

    /// `patina hosts`: every host found, how, and what it says of itself.
    fn list(&mut self) -> i32 {
        let all = self.places.all();
        if all.is_empty() {
            println!("no hosts found");
            println!(
                "  install one (for the toy: `cargo install --path crates/patina-toy` in a patina-lang checkout), or name a built one with `patina hosts link <id> <path>`"
            );
            return 0;
        }
        for p in all {
            println!("{}  {}  {}", p.id, p.found.as_str(), p.path.display());
            match self.describe(&p.path) {
                Ok(d) => {
                    for line in d.version.lines() {
                        println!("  {line}");
                    }
                    if let Err(f) = d.check(&p.id, &p.path) {
                        println!("  can't run it: {}", f.message);
                    }
                    if !d.manifests.is_empty() {
                        println!("  owns {}", d.manifests.join(", "));
                    }
                }
                Err(why) => println!("  not a host: {why}"),
            }
        }
        0
    }

    /// `patina hosts --json`: every host found, as one line of JSON for an editor: a
    /// list of `{id, version, program, found, manifests, usage, error}`, `error` the
    /// reason one can't be run (`null` when it can), and then `version` is `null` and
    /// `manifests` and `usage` are empty.
    fn list_json(&mut self) -> i32 {
        let mut out = Vec::new();
        for p in self.places.all() {
            let answer = self
                .describe(&p.path)
                .and_then(|d| d.check(&p.id, &p.path).map(|()| d).map_err(|f| f.message));
            let (version, manifests, usage, error) = match answer {
                Ok(d) => (Some(d.version), d.manifests, d.usage, None),
                Err(why) => (None, Vec::new(), Vec::new(), Some(why)),
            };
            out.push(json!({
                "id": p.id,
                "version": version,
                "program": shown(&p.path),
                "found": p.found.as_str(),
                "manifests": manifests,
                "usage": usage,
                "error": error,
            }));
        }
        println!("{}", Value::Array(out));
        0
    }

    /// `patina hosts link <id> <path>`.
    fn link(&mut self, id: &str, path: &str) -> Result<i32, Failure> {
        if !valid_id(id) {
            return Err(
                Failure::new(Kind::BadHostId, format!("\"{id}\" is not a host id")).hint(ID_RULE),
            );
        }
        let path = std::path::absolute(current_dir()?.join(path))
            .map_err(|e| Failure::new(Kind::Io, format!("{path}: {e}")))?;
        if !path.is_file() {
            return Err(
                Failure::new(Kind::Io, format!("{}: no such file", path.display()))
                    .hint("build the host first, then link the program the build wrote"),
            );
        }
        let d = self.describe(&path).map_err(|why| {
            Failure::new(
                Kind::NotAHost,
                format!("{} is not a patina host: {why}", path.display()),
            )
            .hint("a host's program answers `--describe` (one built on patina_cli::main_with does)")
            .host(id)
        })?;
        d.check(id, &path)?;
        let file = self.links_file()?;
        let mut links = read_links(&file)?;
        links.insert(id.to_string(), path.clone());
        write_links(&file, &links)?;
        println!(
            "linked host {id} to {} ({})",
            path.display(),
            d.version.lines().next().unwrap_or("")
        );
        Ok(0)
    }

    /// `patina hosts unlink <id>`.
    fn unlink(&mut self, id: &str) -> Result<i32, Failure> {
        let file = self.links_file()?;
        let mut links = read_links(&file)?;
        if links.remove(id).is_none() {
            return Err(
                Failure::new(Kind::Usage, format!("there is no link for host \"{id}\""))
                    .hint("`patina hosts` lists the hosts, and how each was found"),
            );
        }
        write_links(&file, &links)?;
        println!("unlinked host {id}");
        Ok(0)
    }

    fn links_file(&self) -> Result<PathBuf, Failure> {
        self.links_file.clone().ok_or_else(|| {
            Failure::new(Kind::Config, "there is no folder for patina's settings")
                .hint("set PATINA_HOME to a folder for them")
        })
    }

    /// `patina --version`: the front-end's, then each known host's.
    fn version(&mut self) -> i32 {
        let exe = self.exe.as_deref().map(shown).unwrap_or_default();
        match option_env!("PATINA_BUILD_COMMIT").filter(|c| !c.is_empty()) {
            Some(commit) => println!("patina {} ({commit}, the front-end at {exe})", version()),
            None => println!("patina {} (the front-end at {exe})", version()),
        }
        for (p, d) in self.known() {
            let head = format!("{} ({}, {})", p.id, p.found.as_str(), p.path.display());
            match d {
                Ok(d) => {
                    let mut lines = d.version.lines();
                    println!("{head}: {}", lines.next().unwrap_or(""));
                    for line in lines {
                        println!("  {line}");
                    }
                }
                Err(why) => println!("{head}: not a host: {why}"),
            }
        }
        0
    }

    /// `patina help`: the front-end's usage, then each known host's commands.
    fn help(&mut self) -> i32 {
        print!("{USAGE}");
        for (p, d) in self.known() {
            println!();
            println!("{} ({}, {}):", p.id, p.found.as_str(), p.path.display());
            match d {
                Ok(d) => {
                    for line in &d.usage {
                        println!("       patina {line}");
                    }
                }
                Err(why) => println!("  not a host: {why}"),
            }
        }
        0
    }
}

/// The links in `file`: none if it isn't there.
fn read_links(file: &Path) -> Result<BTreeMap<String, PathBuf>, Failure> {
    match std::fs::read_to_string(file) {
        Ok(text) => find::parse_links(&text, file),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(Failure::new(
            Kind::Config,
            format!("{}: {e}", file.display()),
        )),
    }
}

fn write_links(file: &Path, links: &BTreeMap<String, PathBuf>) -> Result<(), Failure> {
    let failed = |e: std::io::Error| Failure::new(Kind::Io, format!("{}: {e}", file.display()));
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    std::fs::write(file, find::links_text(links)).map_err(failed)
}

fn current_dir() -> Result<PathBuf, Failure> {
    std::env::current_dir()
        .map_err(|e| Failure::new(Kind::Io, format!("the current folder can't be read: {e}")))
}

/// The failure for host `id` with no program: which host, and how to get it.
pub fn not_installed(id: &str, for_project: bool) -> Failure {
    let message = if for_project {
        format!("this is a project for the \"{id}\" host, and no patina-{id} is installed")
    } else {
        format!("no patina-{id} is installed for the \"{id}\" host")
    };
    let hint = if id == "toy" {
        "install it with `cargo install --path crates/patina-toy` in a patina-lang checkout, or name a built one with `patina hosts link toy <path>`".to_string()
    } else {
        format!(
            "install the host's program patina-{id} beside patina or on your PATH, or name a built one with `patina hosts link {id} <path>`"
        )
    };
    Failure::new(Kind::NotInstalled, message)
        .hint(hint)
        .host(id)
}
