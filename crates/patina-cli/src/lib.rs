//! The `patina` command for any host, in two parts.
//!
//! - [`front`] is the `patina` a person types: the front-end, a binary of this crate.
//!   It finds the host a project names and runs that host's own program,
//!   `patina-<id>`, with the command line unchanged. It carries no host.
//! - [`main_with`] is a host's program: the toy's `patina-toy` is
//!   `main_with(&[&ToyHost])`, Manifold's `patina-manifold` is
//!   `main_with(&[&ManifoldHost])` in its own repository. It runs what needs no host
//!   itself (`fmt`, `--version`'s first line), answers the front-end's `--describe`,
//!   picks the host that claims the project ([`choose`]), and hands it the command
//!   line. A host claims a project by its manifest: Manifold a folder with `mod.toml`,
//!   the toy one whose `patina.toml` says `host = "toy"`. `--host <id>` overrides the
//!   choice.
//!
//! Everything runs on a thread whose stack is the compiler's
//! ([`patina_syntax::COMPILER_STACK`]), so what fits is the same on every platform.

pub mod fmt;
pub mod front;

/// The version of the protocol between the front-end and a host's program
/// (`patina-<id> --describe`'s `patina-host`): see `docs/hosts.md`, section 6.
pub const HOST_PROTOCOL: u64 = 1;

use std::path::Path;

/// A host a `patina` binary carries: how it is named, which projects are its, and
/// its commands.
pub trait HostFactory: Sync {
    /// Its id, as `--host` names it (`toy`).
    fn id(&self) -> &str;

    /// Whether the project in folder `dir` is this host's: by its manifest.
    fn claims(&self, dir: &Path) -> bool;

    /// Its commands, as the usage line lists them (`check <dir>`, …), one a line.
    fn usage(&self) -> String;

    /// What `--version` says of it: its bundle, its SDKs.
    fn version(&self) -> String {
        format!("host {}\n", self.id())
    }

    /// The manifest files it owns (`mod.toml`): a folder holding one is its project,
    /// whatever else is there. None for a host found through `patina.toml`'s
    /// `[package] host`, which is every host that keeps the core's convention.
    fn manifests(&self) -> &[&str] {
        &[]
    }

    /// Run command `cmd` with the arguments after it (`--host` taken out): the exit
    /// code, or why it couldn't run, which is printed with exit code 2.
    fn run(&self, cmd: &str, args: &[String]) -> Result<i32, String>;
}

/// `--host <id>` taken out of `args`: the id it names.
pub fn take_host(args: &mut Vec<String>) -> Result<Option<String>, String> {
    let Some(at) = args.iter().position(|a| a == "--host") else {
        return Ok(None);
    };
    let id = args
        .get(at + 1)
        .cloned()
        .ok_or("`--host` needs a host's id")?;
    args.drain(at..at + 2);
    Ok(Some(id))
}

/// Which of `hosts` runs a command whose arguments are `args`: the one named (by
/// `--host`, [`take_host`]); else the only one; else the one that claims the first
/// argument naming a folder.
pub fn choose<'h>(
    hosts: &[&'h dyn HostFactory],
    named: Option<&str>,
    args: &[String],
) -> Result<&'h dyn HostFactory, String> {
    if let Some(id) = named {
        return hosts.iter().copied().find(|h| h.id() == id).ok_or_else(|| {
            format!(
                "this patina carries no host `{id}` (it has: {})",
                ids(hosts)
            )
        });
    }
    if let [only] = hosts {
        return Ok(*only);
    }
    for a in args {
        let dir = Path::new(a);
        if !dir.is_dir() {
            continue;
        }
        if let Some(h) = hosts.iter().copied().find(|h| h.claims(dir)) {
            return Ok(h);
        }
    }
    Err(format!(
        "no host claims this project: name its folder, or its host with `--host` ({})",
        ids(hosts)
    ))
}

fn ids(hosts: &[&dyn HostFactory]) -> String {
    hosts.iter().map(|h| h.id()).collect::<Vec<_>>().join(", ")
}

/// The command's name, for its messages: the one the person typed. The front-end
/// says it in `PATINA_PROGRAM` (`patina`); a program run on its own is called as its
/// binary is (`patina-toy`).
fn program() -> String {
    std::env::var("PATINA_PROGRAM")
        .ok()
        .filter(|p| !p.is_empty())
        .unwrap_or_else(binary_name)
}

/// The running binary's name, without its extension (`patina-toy`).
fn binary_name() -> String {
    std::env::args()
        .next()
        .as_deref()
        .map(Path::new)
        .and_then(Path::file_stem)
        .and_then(|s| s.to_str())
        .map_or_else(|| "patina".into(), str::to_string)
}

/// What `--describe` prints for `host`: one line of JSON, the front-end's protocol
/// (`docs/hosts.md`, section 6). `version` is the host's `--version` text, which may
/// hold several lines; `usage` its commands, one an item.
pub fn describe(host: &dyn HostFactory) -> String {
    let text = |s: &str| serde_json::Value::from(s).to_string();
    let list = |items: Vec<&str>| {
        let items: Vec<String> = items.into_iter().map(text).collect();
        format!("[{}]", items.join(","))
    };
    let usage = host.usage();
    format!(
        "{{\"patina-host\":{HOST_PROTOCOL},\"id\":{},\"version\":{},\"manifests\":{},\"usage\":{}}}",
        text(host.id()),
        text(host.version().trim_end()),
        list(host.manifests().to_vec()),
        list(usage.lines().filter(|l| !l.trim().is_empty()).collect()),
    )
}

/// The host `--describe` describes: the one `--host` names, else the only one, else
/// the one the binary is named for (`patina-toy` for `toy`).
fn described<'h>(
    hosts: &[&'h dyn HostFactory],
    named: Option<&str>,
) -> Result<&'h dyn HostFactory, String> {
    if named.is_some() || hosts.len() == 1 {
        return choose(hosts, named, &[]);
    }
    let binary = binary_name();
    let id = binary.strip_prefix("patina-");
    hosts
        .iter()
        .copied()
        .find(|h| Some(h.id()) == id)
        .ok_or_else(|| {
            format!(
                "this program carries several hosts ({}): describe one with `--host <id>`",
                ids(hosts)
            )
        })
}

/// The usage message, for every host carried.
fn usage(name: &str, hosts: &[&dyn HostFactory]) -> String {
    let mut out = format!("usage: {name} fmt [--check] [paths]\n       {name} --version\n");
    for h in hosts {
        for line in h.usage().lines() {
            out.push_str(&format!("       {name} {line}\n"));
        }
    }
    if hosts.len() > 1 {
        out.push_str(&format!(
            "       ({name} --host <{}> … picks the host)\n",
            ids(hosts)
        ));
    }
    out
}

/// Run the command line with `hosts`: the process's exit code.
pub fn main_with(hosts: &[&dyn HostFactory]) -> i32 {
    let name = program();
    let built = std::thread::scope(|s| {
        std::thread::Builder::new()
            .name(name.clone())
            .stack_size(patina_syntax::COMPILER_STACK)
            .spawn_scoped(s, || run(&name, hosts))
            .expect("a thread to build on")
            .join()
    });
    match built {
        Ok(Ok(code)) => code,
        Ok(Err(e)) => {
            eprintln!("{name}: {e}");
            2
        }
        // The thread panicked: its message is already printed.
        Err(_) => 101,
    }
}

fn run(name: &str, hosts: &[&dyn HostFactory]) -> Result<i32, String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let named = take_host(&mut args)?;
    match args.first().map(String::as_str) {
        None | Some("help" | "--help" | "-h") => {
            eprint!("{}", usage(name, hosts));
            return Ok(2);
        }
        Some("--version" | "-V" | "version") => {
            for h in hosts {
                print!("{}", h.version());
            }
            return Ok(0);
        }
        Some("fmt") => {
            let (mut out, mut err) = (std::io::stdout().lock(), std::io::stderr().lock());
            return Ok(fmt::run(&args[1..], &mut out, &mut err));
        }
        Some("--describe") => {
            println!("{}", describe(described(hosts, named.as_deref())?));
            return Ok(0);
        }
        Some(_) => {}
    }
    let host = choose(hosts, named.as_deref(), &args[1..])?;
    let cmd = args.remove(0);
    host.run(&cmd, &args)
}
