//! The `patina` command for any host. The core knows no host, so a binary names the
//! hosts it carries and calls [`main_with`]:
//!
//! - the core's command, `patina` (a binary of `patina-toy`), is
//!   `main_with(&[&ToyHost])`;
//! - Manifold's, also released as `patina`, is `main_with(&[&ManifoldHost])` in its
//!   own repository.
//!
//! [`main_with`] runs what needs no host itself (`fmt`, `--version`'s first line),
//! picks the host that claims the project ([`choose`]), and hands it the command
//! line. A host claims a project by its manifest: Manifold a folder with `mod.toml`,
//! the toy one whose `patina.toml` says `host = "toy"`. `--host <id>` overrides the
//! choice.
//!
//! Everything runs on a thread whose stack is the compiler's
//! ([`patina_syntax::COMPILER_STACK`]), so what fits is the same on every platform.

pub mod fmt;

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

/// The command's name, as its binary is called (`patina`), for its messages.
fn program() -> String {
    std::env::args()
        .next()
        .as_deref()
        .map(Path::new)
        .and_then(Path::file_stem)
        .and_then(|s| s.to_str())
        .map_or_else(|| "patina".into(), str::to_string)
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
        Some(_) => {}
    }
    let host = choose(hosts, named.as_deref(), &args[1..])?;
    let cmd = args.remove(0);
    host.run(&cmd, &args)
}
