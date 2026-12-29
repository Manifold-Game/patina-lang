//! The front-end, `patina`, run as a person runs it, over fake host programs.
//!
//! This test binary is its own fake host: started under a host program's name
//! (`patina-<id>`, a copy of it), it answers `--describe` and prints what it was given
//! (its arguments, `PATINA_PROGRAM`, `PATINA_DISPATCH`) as one line of JSON, then exits
//! with `PATINA_FAKE_EXIT`'s code. So it has its own runner (`harness = false`): the
//! tests run one after another, and a test's name filters them as with libtest.
//!
//! Each test copies the front-end into a folder of its own (`bin/patina`), so the
//! hosts beside it are the test's, and runs it with `PATINA_HOME` and `PATH` of its
//! own.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;

const EXE: &str = std::env::consts::EXE_SUFFIX;

fn main() {
    if let Some(code) = as_helper() {
        std::process::exit(code);
    }
    let tests: &[(&str, fn())] = &[
        (
            "dispatch_passes_arguments_environment_and_exit_code",
            dispatch_passes_arguments_environment_and_exit_code,
        ),
        (
            "host_flag_is_taken_out_and_names_the_host",
            host_flag_is_taken_out_and_names_the_host,
        ),
        (
            "a_link_wins_over_a_sibling_which_wins_over_path",
            a_link_wins_over_a_sibling_which_wins_over_path,
        ),
        (
            "an_owned_manifest_routes_to_its_sibling_host",
            an_owned_manifest_routes_to_its_sibling_host,
        ),
        (
            "a_missing_host_says_which_and_how_to_get_it",
            a_missing_host_says_which_and_how_to_get_it,
        ),
        (
            "a_project_with_no_host_is_an_error",
            a_project_with_no_host_is_an_error,
        ),
        (
            "the_front_end_never_runs_itself_as_a_host",
            the_front_end_never_runs_itself_as_a_host,
        ),
        (
            "the_describe_cache_refreshes_when_a_host_is_rebuilt",
            the_describe_cache_refreshes_when_a_host_is_rebuilt,
        ),
        ("a_newer_protocol_is_refused", a_newer_protocol_is_refused),
        (
            "which_json_answers_and_fails_in_json",
            which_json_answers_and_fails_in_json,
        ),
        ("hosts_link_unlink_and_list", hosts_link_unlink_and_list),
        ("hosts_json_lists_every_host", hosts_json_lists_every_host),
        (
            "new_goes_to_the_only_host_installed",
            new_goes_to_the_only_host_installed,
        ),
        (
            "new_with_several_hosts_needs_host",
            new_with_several_hosts_needs_host,
        ),
        (
            "new_on_a_host_without_new_is_refused",
            new_on_a_host_without_new_is_refused,
        ),
        (
            "version_and_help_name_the_known_hosts",
            version_and_help_name_the_known_hosts,
        ),
        ("fmt_needs_no_host", fmt_needs_no_host),
        (
            "a_cmd_host_runs_through_cmd_on_windows",
            a_cmd_host_runs_through_cmd_on_windows,
        ),
        (
            "ctrl_c_is_the_host_s_on_windows",
            ctrl_c_is_the_host_s_on_windows,
        ),
    ];
    // Asked for their names (`cargo nextest`): each, none of them ignored.
    if std::env::args().any(|a| a == "--list") {
        if std::env::args().all(|a| a != "--ignored") {
            for (name, _) in tests {
                println!("{name}: test");
            }
        }
        return;
    }
    let filters: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| !a.starts_with('-'))
        .collect();
    let mut failed = Vec::new();
    let mut ran = 0;
    for (name, test) in tests {
        if !filters.is_empty() && !filters.iter().any(|f| name.contains(f.as_str())) {
            continue;
        }
        ran += 1;
        println!("test {name} ...");
        match std::panic::catch_unwind(test) {
            Ok(()) => println!("test {name} ... ok"),
            Err(_) => {
                println!("test {name} ... FAILED");
                failed.push(*name);
            }
        }
    }
    println!(
        "\ntest result: {}. {} passed; {} failed",
        if failed.is_empty() { "ok" } else { "FAILED" },
        ran - failed.len(),
        failed.len()
    );
    if !failed.is_empty() {
        for name in &failed {
            println!("    {name}");
        }
        std::process::exit(101);
    }
}

// ---------------------------------------------------------------------------
// The fake host, and the Ctrl+C driver.

/// Run as the fake host or the Ctrl+C driver, when this binary is started as one:
/// the exit code.
fn as_helper() -> Option<i32> {
    let exe = std::env::current_exe().ok()?;
    let stem = exe.file_stem()?.to_str()?.to_string();
    if let Some(id) = stem.strip_prefix("patina-") {
        return Some(fake_host(&exe, id));
    }
    let root = std::env::var("PATINA_TEST_CTRL_C_DRIVER").ok()?;
    Some(ctrl_c_driver(Path::new(&root)))
}

fn fake_host(exe: &Path, id: &str) -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--describe") {
        // A test's own answer, beside the program; else a host on `main_with`'s.
        match std::fs::read_to_string(exe.with_extension("describe")) {
            Ok(text) => print!("{text}"),
            Err(_) => println!(
                "{}",
                serde_json::json!({
                    "patina-host": 1,
                    "id": id,
                    "version": format!("fake {id} 1\nsecond line"),
                    "manifests": [],
                    "usage": [format!("fake-{id} <dir>")],
                })
            ),
        }
        return 0;
    }
    if args.first().map(String::as_str) == Some("trap") {
        return trap_ctrl_c(Path::new(&args[2]));
    }
    let var = |k: &str| std::env::var(k).ok();
    println!(
        "{}",
        serde_json::json!({
            "exe": exe.display().to_string(),
            "args": args,
            "program": var("PATINA_PROGRAM"),
            "dispatch": var("PATINA_DISPATCH"),
        })
    );
    var("PATINA_FAKE_EXIT")
        .and_then(|c| c.parse().ok())
        .unwrap_or(0)
}

/// The fake host's `trap`: catch Ctrl+C, say it is ready in `ready`, and on Ctrl+C
/// exit 42 (3 if none comes).
#[cfg(windows)]
fn trap_ctrl_c(ready: &Path) -> i32 {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    static CAUGHT: AtomicBool = AtomicBool::new(false);
    unsafe extern "system" fn caught(_: u32) -> windows_sys::core::BOOL {
        CAUGHT.store(true, Ordering::SeqCst);
        1
    }
    // SAFETY: restoring Ctrl+C's processing, then adding a handler that only sets an
    // atomic.
    unsafe {
        SetConsoleCtrlHandler(None, 0);
        SetConsoleCtrlHandler(Some(caught), 1);
    }
    std::fs::write(ready, "ready").unwrap();
    for _ in 0..2000 {
        if CAUGHT.load(Ordering::SeqCst) {
            return 42;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    3
}

#[cfg(not(windows))]
fn trap_ctrl_c(_: &Path) -> i32 {
    3
}

/// On its own console: run the front-end over a host that traps Ctrl+C, send Ctrl+C
/// to the console, and exit with the front-end's code (the host's 42, if the front-end
/// waited for it).
#[cfg(windows)]
fn ctrl_c_driver(root: &Path) -> i32 {
    use windows_sys::Win32::System::Console::{
        CTRL_C_EVENT, GenerateConsoleCtrlEvent, SetConsoleCtrlHandler,
    };
    unsafe extern "system" fn handled(_: u32) -> windows_sys::core::BOOL {
        1
    }
    // SAFETY: Ctrl+C processed again (an "ignore" from a parent would be inherited by
    // the front-end and its host), and handled here, so the driver survives its own.
    unsafe {
        SetConsoleCtrlHandler(None, 0);
        SetConsoleCtrlHandler(Some(handled), 1);
    }
    let ready = root.join("ready");
    let _ = std::fs::remove_file(&ready);
    let lab = Lab::at(root);
    let mut child = lab
        .patina(&[
            "trap",
            lab.project_path("trapped").to_str().unwrap(),
            ready.to_str().unwrap(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..2000 {
        if ready.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    if !ready.exists() {
        let _ = child.kill();
        let _ = child.wait();
        return 4;
    }
    // SAFETY: a plain call; every process on this console gets Ctrl+C.
    unsafe {
        GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0);
    }
    child.wait().unwrap().code().unwrap_or(5)
}

#[cfg(not(windows))]
fn ctrl_c_driver(_: &Path) -> i32 {
    5
}

// ---------------------------------------------------------------------------
// The lab: a front-end of its own, its hosts and projects.

struct Lab {
    root: PathBuf,
}

impl Lab {
    /// A fresh lab for test `name`: the front-end copied into `bin`.
    fn new(name: &str) -> Lab {
        let root = std::env::temp_dir().join(format!("patina-front-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["bin", "home", "path", "dev", "projects"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        std::fs::copy(
            env!("CARGO_BIN_EXE_patina"),
            root.join("bin").join(format!("patina{EXE}")),
        )
        .unwrap();
        Lab { root }
    }

    /// The lab already at `root`, for the Ctrl+C driver, which only Windows runs.
    #[cfg(windows)]
    fn at(root: &Path) -> Lab {
        Lab {
            root: root.to_path_buf(),
        }
    }

    fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    fn front(&self) -> PathBuf {
        self.bin().join(format!("patina{EXE}"))
    }

    /// A fake host `id` in `dir` (`bin`, `path` or `dev`): this binary, copied.
    fn host(&self, dir: &str, id: &str) -> PathBuf {
        let to = self.root.join(dir).join(format!("patina-{id}{EXE}"));
        std::fs::copy(std::env::current_exe().unwrap(), &to).unwrap();
        to
    }

    /// A fake host `id` in `dir` that makes projects: its usage lists `new`.
    fn maker(&self, dir: &str, id: &str) -> PathBuf {
        let to = self.host(dir, id);
        std::fs::write(
            to.with_extension("describe"),
            serde_json::json!({
                "patina-host": 1,
                "id": id,
                "version": format!("maker {id} 1"),
                "manifests": [],
                "usage": ["new <path> [--name <name>]", format!("fake-{id} <dir>")],
            })
            .to_string(),
        )
        .unwrap();
        to
    }

    fn project_path(&self, name: &str) -> PathBuf {
        self.root.join("projects").join(name)
    }

    /// A project `name` whose `patina.toml` is `toml`, with a script in `scripts`.
    fn project(&self, name: &str, toml: &str) -> PathBuf {
        let dir = self.project_path(name);
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(dir.join("patina.toml"), toml).unwrap();
        std::fs::write(dir.join("scripts").join("main.pta"), "").unwrap();
        dir
    }

    /// A toy-style project for host `id`.
    fn project_for(&self, name: &str, id: &str) -> PathBuf {
        self.project(
            name,
            &format!("[package]\nname = \"{name}\"\nhost = \"{id}\"\n"),
        )
    }

    /// The front-end with `args`, in the lab's projects folder, with the lab's
    /// `PATINA_HOME` and `PATH` (and the system folder, for `cmd` on Windows).
    fn patina(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(self.front());
        let mut path = vec![self.root.join("path")];
        if let Some(system) = std::env::var_os("SystemRoot") {
            path.push(PathBuf::from(system).join("System32"));
        }
        cmd.args(args)
            .current_dir(self.root.join("projects"))
            .env("PATINA_HOME", self.root.join("home"))
            .env("PATH", std::env::join_paths(path).unwrap())
            .env_remove("PATINA_PROGRAM")
            .env_remove("PATINA_DISPATCH")
            .env_remove("PATINA_FAKE_EXIT")
            .env_remove("PATINA_TEST_CTRL_C_DRIVER")
            .stdin(Stdio::null());
        cmd
    }

    fn run(&self, args: &[&str]) -> Ran {
        Ran::of(self.patina(args).output().unwrap())
    }
}

/// A run: its exit code and what it printed.
struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Ran {
    fn of(out: Output) -> Ran {
        Ran {
            code: out.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
            err: String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
        }
    }

    /// What the fake host printed.
    fn host(&self) -> Value {
        let line = self
            .out
            .lines()
            .last()
            .unwrap_or_else(|| panic!("no output; stderr: {}", self.err));
        serde_json::from_str(line).unwrap_or_else(|_| {
            panic!(
                "not the fake host's line: {}\nstderr: {}",
                self.out, self.err
            )
        })
    }
}

fn same(a: &Path, b: &str) -> bool {
    std::fs::canonicalize(a).ok() == std::fs::canonicalize(b).ok()
}

// ---------------------------------------------------------------------------
// The tests.

fn dispatch_passes_arguments_environment_and_exit_code() {
    let lab = Lab::new("pass");
    lab.host("bin", "fakea");
    let dir = lab.project_for("garden", "fakea");
    let mut cmd = lab.patina(&["run", "garden", "Counter.total", "--ticks", "3", "a b"]);
    let ran = Ran::of(cmd.env("PATINA_FAKE_EXIT", "7").output().unwrap());
    assert_eq!(ran.code, 7, "{}", ran.err);
    let host = ran.host();
    assert_eq!(
        host["args"],
        serde_json::json!(["run", "garden", "Counter.total", "--ticks", "3", "a b"])
    );
    assert_eq!(host["program"], "patina");
    assert_eq!(host["dispatch"], "fakea");
    // A file in the project, and the current folder, route the same way.
    let file = dir.join("scripts").join("main.pta");
    let ran = lab.run(&["check", file.to_str().unwrap()]);
    assert_eq!(
        (ran.code, ran.host()["args"][0].clone()),
        (0, "check".into())
    );
    let ran = Ran::of(
        lab.patina(&["lsp"])
            .current_dir(dir.join("scripts"))
            .output()
            .unwrap(),
    );
    assert_eq!(
        ran.host()["args"],
        serde_json::json!(["lsp"]),
        "{}",
        ran.err
    );
}

fn host_flag_is_taken_out_and_names_the_host() {
    let lab = Lab::new("hostflag");
    lab.host("bin", "fakea");
    lab.host("bin", "fakeb");
    lab.project_for("garden", "fakea");
    let ran = lab.run(&["run", "--host", "fakeb", "garden", "--flag"]);
    let host = ran.host();
    assert_eq!(host["args"], serde_json::json!(["run", "garden", "--flag"]));
    assert!(
        host["exe"].as_str().unwrap().contains("patina-fakeb"),
        "{host}"
    );
    // Outside any project.
    let ran = lab.run(&["--host", "fakeb", "lsp"]);
    assert_eq!(ran.host()["args"], serde_json::json!(["lsp"]));
    let ran = lab.run(&["--host", "../x", "lsp"]);
    assert_eq!(ran.code, 2);
    assert!(
        ran.err.contains("`--host ../x`: not a host id"),
        "{}",
        ran.err
    );
}

fn a_link_wins_over_a_sibling_which_wins_over_path() {
    let lab = Lab::new("order");
    let linked = lab.host("dev", "order");
    let sibling = lab.host("bin", "order");
    let on_path = lab.host("path", "order");
    lab.project_for("p", "order");
    let ran = lab.run(&["hosts", "link", "order", linked.to_str().unwrap()]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(ran.out.contains("linked host order to"), "{}", ran.out);
    let exe = |ran: Ran| ran.host()["exe"].as_str().unwrap().to_string();
    assert!(same(&linked, &exe(lab.run(&["check", "p"]))));
    lab.run(&["hosts", "unlink", "order"]);
    assert!(same(&sibling, &exe(lab.run(&["check", "p"]))));
    std::fs::remove_file(&sibling).unwrap();
    assert!(same(&on_path, &exe(lab.run(&["check", "p"]))));
    let which: Value = serde_json::from_str(&lab.run(&["which", "p", "--json"]).out).unwrap();
    assert_eq!(which["found"], "path");
}

fn an_owned_manifest_routes_to_its_sibling_host() {
    let lab = Lab::new("owned");
    let host = lab.host("bin", "modhost");
    std::fs::write(
        host.with_extension("describe"),
        r#"{"patina-host":1,"id":"modhost","version":"mod host 1","manifests":["mod.toml"],"usage":[]}"#,
    )
    .unwrap();
    lab.host("bin", "fakea");
    let dir = lab.project_for("both", "fakea");
    std::fs::write(dir.join("mod.toml"), "").unwrap();
    let ran = lab.run(&["build", "both"]);
    assert!(
        ran.host()["exe"]
            .as_str()
            .unwrap()
            .contains("patina-modhost"),
        "{}",
        ran.out
    );
    // A host only on PATH owns nothing until it is linked: the patina.toml decides.
    let lab = Lab::new("owned-path");
    let host = lab.host("path", "modhost");
    std::fs::write(
        host.with_extension("describe"),
        r#"{"patina-host":1,"id":"modhost","manifests":["mod.toml"]}"#,
    )
    .unwrap();
    lab.host("bin", "fakea");
    let dir = lab.project_for("both", "fakea");
    std::fs::write(dir.join("mod.toml"), "").unwrap();
    let ran = lab.run(&["build", "both"]);
    assert!(
        ran.host()["exe"].as_str().unwrap().contains("patina-fakea"),
        "{}",
        ran.out
    );
}

fn a_missing_host_says_which_and_how_to_get_it() {
    let lab = Lab::new("missing");
    lab.project_for("p", "nothere");
    let ran = lab.run(&["run", "p"]);
    assert_eq!(ran.code, 2);
    assert!(
        ran.err.contains(
            "this is a project for the \"nothere\" host, and no patina-nothere is installed"
        ),
        "{}",
        ran.err
    );
    assert!(
        ran.err.contains("patina hosts link nothere <path>"),
        "{}",
        ran.err
    );
    lab.project_for("t", "toy");
    let ran = lab.run(&["run", "t"]);
    assert!(
        ran.err.contains("cargo install --path crates/patina-toy"),
        "{}",
        ran.err
    );
    let ran = lab.run(&["run"]);
    assert!(ran.err.contains("no patina project in"), "{}", ran.err);
}

fn a_project_with_no_host_is_an_error() {
    let lab = Lab::new("nohost");
    lab.host("bin", "toy");
    lab.project("p", "[package]\nname = \"p\"\n");
    let ran = lab.run(&["run", "p"]);
    assert_eq!(ran.code, 2);
    assert!(ran.err.contains("patina.toml names no host"), "{}", ran.err);
    assert!(
        ran.err.contains("add `host = \"<id>\"` under `[package]`"),
        "{}",
        ran.err
    );
}

fn the_front_end_never_runs_itself_as_a_host() {
    let lab = Lab::new("loop");
    // A copy of the front-end installed as a host's program: it doesn't describe
    // itself as a host, so it is never run.
    std::fs::copy(lab.front(), lab.bin().join(format!("patina-loop{EXE}"))).unwrap();
    lab.project_for("p", "loop");
    let ran = lab.run(&["check", "p"]);
    assert_eq!(ran.code, 2);
    assert!(ran.err.contains("is not a patina host"), "{}", ran.err);
    assert!(
        ran.err
            .contains("this is the patina front-end, not a host's program"),
        "{}",
        ran.err
    );
    // Run as a dispatched host anyway, it refuses.
    let ran = Ran::of(
        Command::new(lab.bin().join(format!("patina-loop{EXE}")))
            .args(["check", "p"])
            .env("PATINA_DISPATCH", "loop")
            .output()
            .unwrap(),
    );
    assert_eq!(ran.code, 2);
    assert!(
        ran.err
            .contains("this is the patina front-end, run as the \"loop\" host's program"),
        "{}",
        ran.err
    );
    // A link to the front-end itself is refused, and so is one written by hand.
    let ran = lab.run(&["hosts", "link", "loop", lab.front().to_str().unwrap()]);
    assert_eq!(ran.code, 2);
    assert!(
        ran.err.contains("it is this patina, the front-end"),
        "{}",
        ran.err
    );
    std::fs::write(
        lab.root.join("home").join("hosts.toml"),
        format!("[links]\nloop = '{}'\n", lab.front().display()),
    )
    .unwrap();
    let ran = lab.run(&["check", "p"]);
    assert_eq!(ran.code, 2);
    assert!(
        ran.err.contains("it is this patina, the front-end"),
        "{}",
        ran.err
    );
    // Dispatched too deep: a host that runs patina, which runs it again.
    std::fs::remove_file(lab.root.join("home").join("hosts.toml")).unwrap();
    lab.host("bin", "fakea");
    lab.project_for("q", "fakea");
    let ran = Ran::of(
        lab.patina(&["check", "q"])
            .env("PATINA_DISPATCH", "a,b,c,d,e,f,g,h")
            .output()
            .unwrap(),
    );
    assert_eq!(ran.code, 2);
    assert!(ran.err.contains("8 deep"), "{}", ran.err);
    let ran = Ran::of(
        lab.patina(&["check", "q"])
            .env("PATINA_DISPATCH", "outer")
            .output()
            .unwrap(),
    );
    assert_eq!(ran.host()["dispatch"], "outer,fakea");
}

fn the_describe_cache_refreshes_when_a_host_is_rebuilt() {
    let lab = Lab::new("cache");
    let host = lab.host("bin", "fakea");
    let answer =
        |v: &str| format!(r#"{{"patina-host":1,"id":"fakea","version":"{v}","manifests":[]}}"#);
    std::fs::write(host.with_extension("describe"), answer("one")).unwrap();
    assert!(lab.run(&["hosts"]).out.contains("  one\n"));
    assert!(lab.root.join("home").join("hosts.json").is_file());
    // The answer changes but the program doesn't: the cached answer stands.
    std::fs::write(host.with_extension("describe"), answer("two")).unwrap();
    assert!(lab.run(&["hosts"]).out.contains("  one\n"));
    // Rebuilt (a byte longer, and newer): asked again.
    std::thread::sleep(std::time::Duration::from_millis(20));
    let mut bytes = std::fs::read(&host).unwrap();
    bytes.push(0);
    std::fs::write(&host, bytes).unwrap();
    let ran = lab.run(&["hosts"]);
    assert!(ran.out.contains("  two\n"), "{}", ran.out);
}

fn a_newer_protocol_is_refused() {
    let lab = Lab::new("protocol");
    let host = lab.host("bin", "fakea");
    std::fs::write(
        host.with_extension("describe"),
        r#"{"patina-host":99,"id":"fakea","manifests":[]}"#,
    )
    .unwrap();
    lab.project_for("p", "fakea");
    let ran = lab.run(&["check", "p"]);
    assert_eq!(ran.code, 2);
    assert!(
        ran.err
            .contains("speaks host protocol 99, newer than this patina's (1)"),
        "{}",
        ran.err
    );
    assert!(ran.err.contains("update patina"), "{}", ran.err);
}

fn which_json_answers_and_fails_in_json() {
    let lab = Lab::new("which");
    let host = lab.host("bin", "fakea");
    let dir = lab.project_for("p", "fakea");
    let ran = lab.run(&["which", "p/scripts/main.pta", "--json"]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    let w: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(w["host"], "fakea");
    assert_eq!(w["found"], "sibling");
    assert!(same(&host, w["program"].as_str().unwrap()));
    assert!(same(&dir, w["project"].as_str().unwrap()));
    assert!(same(
        &dir.join("patina.toml"),
        w["manifest"].as_str().unwrap()
    ));
    let mut keys: Vec<&String> = w.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["found", "host", "manifest", "program", "project"]);
    // Text, for a person.
    let ran = lab.run(&["which", "p"]);
    assert!(
        ran.out.starts_with("host      fakea\nprogram   "),
        "{}",
        ran.out
    );
    // A failure, in JSON on stdout, for an editor to show.
    lab.project_for("q", "nothere");
    let ran = lab.run(&["which", "q", "--json"]);
    assert_eq!(ran.code, 2);
    let e: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(e["kind"], "not-installed");
    assert_eq!(e["host"], "nothere");
    assert!(
        e["error"]
            .as_str()
            .unwrap()
            .contains("no patina-nothere is installed")
    );
    assert!(
        e["hint"]
            .as_str()
            .unwrap()
            .contains("patina hosts link nothere")
    );
    assert!(same(&lab.project_path("q"), e["project"].as_str().unwrap()));
    // --host names the host; a project of another host is not its.
    let w: Value =
        serde_json::from_str(&lab.run(&["which", "--host", "fakea", "--json"]).out).unwrap();
    assert_eq!(
        (w["host"].clone(), w["project"].clone()),
        ("fakea".into(), Value::Null)
    );
}

fn hosts_link_unlink_and_list() {
    let lab = Lab::new("hosts");
    let ran = lab.run(&["hosts"]);
    assert!(ran.out.starts_with("no hosts found"), "{}", ran.out);
    let dev = lab.host("dev", "fakea");
    lab.host("path", "fakeb");
    // A program that isn't the host it is linked as.
    let ran = lab.run(&["hosts", "link", "other", dev.to_str().unwrap()]);
    assert_eq!(ran.code, 2);
    assert!(
        ran.err.contains("says it is host \"fakea\", not \"other\""),
        "{}",
        ran.err
    );
    let ran = lab.run(&["hosts", "link", "fakea", "../dev/nothere"]);
    assert!(ran.err.contains("no such file"), "{}", ran.err);
    // Relative to the current folder.
    let rel = format!("../dev/patina-fakea{EXE}");
    assert_eq!(lab.run(&["hosts", "link", "fakea", &rel]).code, 0);
    let links = std::fs::read_to_string(lab.root.join("home").join("hosts.toml")).unwrap();
    assert!(links.contains("[links]\nfakea = '"), "{links}");
    let ran = lab.run(&["hosts"]);
    assert!(ran.out.contains("fakea  link  "), "{}", ran.out);
    assert!(ran.out.contains("fakeb  path  "), "{}", ran.out);
    assert!(
        ran.out.contains("  fake fakea 1\n  second line\n"),
        "{}",
        ran.out
    );
    assert_eq!(lab.run(&["hosts", "unlink", "fakea"]).code, 0);
    let ran = lab.run(&["hosts", "unlink", "fakea"]);
    assert!(
        ran.err.contains("there is no link for host \"fakea\""),
        "{}",
        ran.err
    );
    assert!(!lab.run(&["hosts"]).out.contains("fakea"));
}

fn version_and_help_name_the_known_hosts() {
    let lab = Lab::new("version");
    lab.host("bin", "fakea");
    let ran = lab.run(&["--version"]);
    assert_eq!(ran.code, 0);
    let mut lines = ran.out.lines();
    assert!(lines.next().unwrap().starts_with("patina "), "{}", ran.out);
    let line = lines.next().unwrap();
    assert!(
        line.starts_with("fakea (sibling, ") && line.ends_with(": fake fakea 1"),
        "{line}"
    );
    assert_eq!(lines.next(), Some("  second line"));
    let ran = lab.run(&["help"]);
    assert_eq!(ran.code, 0);
    assert!(
        ran.out.starts_with("usage: patina <command>"),
        "{}",
        ran.out
    );
    assert!(
        ran.out.contains("       patina fake-fakea <dir>\n"),
        "{}",
        ran.out
    );
    let ran = lab.run(&[]);
    assert_eq!(ran.code, 2);
    assert!(ran.err.starts_with("usage: patina"), "{}", ran.err);
}

fn fmt_needs_no_host() {
    let lab = Lab::new("fmt");
    let dir = lab.project("p", "[package]\nname = \"p\"\n");
    let file = dir.join("scripts").join("main.pta");
    std::fs::write(&file, "actor A {\n    var count=0\n}\n").unwrap();
    let ran = lab.run(&["fmt", "--check", file.to_str().unwrap()]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(
        ran.out.contains("not formatted") || ran.err.contains("not formatted"),
        "{}{}",
        ran.out,
        ran.err
    );
}

fn a_cmd_host_runs_through_cmd_on_windows() {
    if !cfg!(windows) {
        return;
    }
    let lab = Lab::new("cmd");
    std::fs::write(
        lab.root.join("path").join("patina-cmdhost.cmd"),
        "@echo off\r\n\
         if \"%~1\"==\"--describe\" (\r\n\
         echo {\"patina-host\":1,\"id\":\"cmdhost\",\"version\":\"cmd 1\",\"manifests\":[]}\r\n\
         exit /b 0\r\n\
         )\r\n\
         echo args: %*\r\n\
         echo program: %PATINA_PROGRAM%\r\n\
         exit /b 5\r\n",
    )
    .unwrap();
    lab.project_for("p", "cmdhost");
    let ran = lab.run(&["run", "p", "two words"]);
    assert_eq!(ran.code, 5, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("args: run p \"two words\""), "{}", ran.out);
    assert!(ran.out.contains("program: patina"), "{}", ran.out);
}

fn ctrl_c_is_the_host_s_on_windows() {
    if !cfg!(windows) {
        return;
    }
    let lab = Lab::new("ctrlc");
    lab.host("bin", "trapper");
    lab.project_for("trapped", "trapper");
    // The driver runs on a console of its own, with no window, so the Ctrl+C it sends
    // reaches only it, the front-end and the host.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let status = Command::new(std::env::current_exe().unwrap())
            .env("PATINA_TEST_CTRL_C_DRIVER", &lab.root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .unwrap();
        assert_eq!(
            status.code(),
            Some(42),
            "the front-end gives back the host's code after Ctrl+C (3: the host saw none; 4: it never started; 0xC000013A: the front-end died)"
        );
    }
}

fn hosts_json_lists_every_host() {
    let lab = Lab::new("hostsjson");
    assert_eq!(lab.run(&["hosts", "--json"]).out, "[]\n");
    let a = lab.maker("bin", "fakea");
    let b = lab.host("path", "fakeb");
    let bad = lab.host("path", "fakec");
    std::fs::write(
        bad.with_extension("describe"),
        r#"{"patina-host":99,"id":"fakec","manifests":[]}"#,
    )
    .unwrap();
    let ran = lab.run(&["hosts", "--json"]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(ran.out.lines().count(), 1, "{}", ran.out);
    let hosts: Value = serde_json::from_str(&ran.out).unwrap();
    let hosts = hosts.as_array().unwrap();
    let ids: Vec<&str> = hosts.iter().map(|h| h["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["fakea", "fakeb", "fakec"]);
    let mut keys: Vec<&String> = hosts[0].as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "error",
            "found",
            "id",
            "manifests",
            "program",
            "usage",
            "version"
        ]
    );
    assert_eq!(hosts[0]["found"], "sibling");
    assert!(same(&a, hosts[0]["program"].as_str().unwrap()));
    assert_eq!(hosts[0]["version"], "maker fakea 1");
    assert_eq!(hosts[0]["usage"][0], "new <path> [--name <name>]");
    assert_eq!(hosts[0]["error"], Value::Null);
    assert_eq!(hosts[1]["found"], "path");
    assert!(same(&b, hosts[1]["program"].as_str().unwrap()));
    assert_eq!(hosts[1]["version"], "fake fakeb 1\nsecond line");
    // One that can't be run says why, and offers nothing.
    assert!(
        hosts[2]["error"]
            .as_str()
            .unwrap()
            .contains("speaks host protocol 99"),
        "{}",
        hosts[2]
    );
    assert_eq!(hosts[2]["version"], Value::Null);
    assert_eq!(hosts[2]["usage"], serde_json::json!([]));
}

fn new_goes_to_the_only_host_installed() {
    let lab = Lab::new("newone");
    let ran = lab.run(&["new", "garden"]);
    assert_eq!(ran.code, 2);
    assert!(
        ran.err
            .contains("no patina host is installed to make the project"),
        "{}",
        ran.err
    );
    assert!(
        ran.err.contains("patina hosts link <id> <path>"),
        "{}",
        ran.err
    );
    // The only host, found on PATH alone: `new` is the one command that looks there.
    lab.maker("path", "fakea");
    let ran = lab.run(&["new", "garden", "--name", "g"]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    let host = ran.host();
    assert_eq!(
        host["args"],
        serde_json::json!(["new", "garden", "--name", "g"])
    );
    assert_eq!(host["program"], "patina");
    assert_eq!(host["dispatch"], "fakea");
    // `--host` names it as well, and is taken out.
    let ran = lab.run(&["new", "--host", "fakea", "garden"]);
    assert_eq!(ran.host()["args"], serde_json::json!(["new", "garden"]));
    // A path is needed.
    let ran = lab.run(&["new"]);
    assert_eq!(ran.code, 2);
    assert!(
        ran.err.contains("usage: patina new <path> [--host <id>]"),
        "{}",
        ran.err
    );
}

fn new_with_several_hosts_needs_host() {
    let lab = Lab::new("newmany");
    lab.maker("bin", "fakea");
    lab.host("bin", "fakec");
    lab.maker("path", "fakeb");
    // The path is what follows no option: not `--name`'s value.
    let ran = lab.run(&["new", "--name", "g", "my garden"]);
    assert_eq!(ran.code, 2);
    assert!(
        ran.err.contains(
            "several hosts are installed (fakea (sibling), fakec (sibling, can't make projects), fakeb (path))"
        ),
        "{}",
        ran.err
    );
    assert!(
        ran.err
            .contains("pick one with `--host <id>`, as `patina new \"my garden\" --host fakea`"),
        "{}",
        ran.err
    );
    let ran = lab.run(&["new", "garden", "--host", "fakeb"]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    let host = ran.host();
    assert_eq!(host["args"], serde_json::json!(["new", "garden"]));
    assert!(
        host["exe"].as_str().unwrap().contains("patina-fakeb"),
        "{host}"
    );
}

fn new_on_a_host_without_new_is_refused() {
    let lab = Lab::new("newnone");
    lab.host("bin", "fakec");
    let ran = lab.run(&["new", "garden"]);
    assert_eq!(ran.code, 2);
    assert!(
        ran.err.contains("the \"fakec\" host can't make projects"),
        "{}",
        ran.err
    );
    assert!(ran.err.contains("has no `new` command"), "{}", ran.err);
    // A host named that isn't installed says how to get it.
    let ran = lab.run(&["new", "garden", "--host", "toy"]);
    assert_eq!(ran.code, 2);
    assert!(
        ran.err.contains("cargo install --path crates/patina-toy"),
        "{}",
        ran.err
    );
}
