//! The toy through the front-end, as a person types it: `patina check` inside a toy
//! project, with no folder named; and `patina new`, then `patina run`, on the project
//! the toy made.
//!
//! The front-end is this test binary: copied as `patina`, it runs
//! `patina_cli::front::main`, the code of the `patina` binary itself. Beside it is a
//! copy of `patina-toy`, so the front-end finds the toy as its sibling. So it has its
//! own runner (`harness = false`).

use std::path::{Path, PathBuf};
use std::process::Command;

const EXE: &str = std::env::consts::EXE_SUFFIX;

fn main() {
    let exe = std::env::current_exe().unwrap();
    if exe.file_stem().and_then(|s| s.to_str()) == Some("patina") {
        std::process::exit(patina_cli::front::main());
    }
    let tests: &[(&str, fn())] = &[
        (
            "patina_with_no_folder_runs_the_toy_on_the_project_around_it",
            patina_with_no_folder_runs_the_toy_on_the_project_around_it,
        ),
        (
            "patina_new_makes_a_toy_project_that_runs",
            patina_new_makes_a_toy_project_that_runs,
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
    let mut failed = 0;
    for (name, test) in tests {
        if !filters.is_empty() && !filters.iter().any(|f| name.contains(f.as_str())) {
            continue;
        }
        match std::panic::catch_unwind(test) {
            Ok(()) => println!("test {name} ... ok"),
            Err(_) => {
                println!("test {name} ... FAILED");
                failed += 1;
            }
        }
    }
    println!(
        "\ntest result: {}. {failed} failed",
        if failed == 0 { "ok" } else { "FAILED" }
    );
    if failed > 0 {
        std::process::exit(101);
    }
}

/// A folder for this test: `bin` holding `patina` and `patina-toy`, `home` for the
/// front-end's files, and a copy of the counter.
fn lab() -> (PathBuf, PathBuf) {
    lab_named("front-end")
}

/// [`lab`], in a folder of its own for each test.
fn lab_named(name: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("patina-toy-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(root.join("home")).unwrap();
    std::fs::copy(
        std::env::current_exe().unwrap(),
        bin.join(format!("patina{EXE}")),
    )
    .unwrap();
    std::fs::copy(
        env!("CARGO_BIN_EXE_patina-toy"),
        bin.join(format!("patina-toy{EXE}")),
    )
    .unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../hosts/toy/examples/counter");
    let counter = root.join("counter");
    std::fs::create_dir_all(counter.join("scripts")).unwrap();
    std::fs::copy(from.join("patina.toml"), counter.join("patina.toml")).unwrap();
    std::fs::copy(
        from.join("scripts/counter.pta"),
        counter.join("scripts/counter.pta"),
    )
    .unwrap();
    (root, counter)
}

fn patina_with_no_folder_runs_the_toy_on_the_project_around_it() {
    let (root, counter) = lab();
    let patina = |args: &[&str]| {
        let out = Command::new(root.join("bin").join(format!("patina{EXE}")))
            .args(args)
            .current_dir(counter.join("scripts"))
            .env("PATINA_HOME", root.join("home"))
            .env("PATH", root.join("home"))
            .env_remove("PATINA_PROGRAM")
            .env_remove("PATINA_DISPATCH")
            .output()
            .unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let (code, out, err) = patina(&["check"]);
    assert_eq!(
        (code, out.as_str()),
        (0, "counter: 1 script checked\n"),
        "{err}"
    );
    let (code, out, err) = patina(&["run", "Counter.total", "--ticks", "1"]);
    assert_eq!(code, 0, "{err}");
    assert!(
        out.ends_with("= 1\nstore Counter--version = 1\nstore Counter.count = 1\n"),
        "{out}"
    );
    // The toy's messages name the command typed.
    let (code, _, err) = patina(&["run", "Counter.total", "extra"]);
    assert_eq!(code, 2);
    assert!(
        err.starts_with("patina: `run` doesn't take `extra`"),
        "{err}"
    );
}

fn patina_new_makes_a_toy_project_that_runs() {
    let (root, _) = lab_named("front-end-new");
    let patina = |args: &[&str]| {
        let out = Command::new(root.join("bin").join(format!("patina{EXE}")))
            .args(args)
            .current_dir(&root)
            .env("PATINA_HOME", root.join("home"))
            .env("PATH", root.join("home"))
            .env_remove("PATINA_PROGRAM")
            .env_remove("PATINA_DISPATCH")
            .output()
            .unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    // The toy is the only host installed, so `new` needs no `--host`.
    let (code, out, err) = patina(&["new", "garden"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.ends_with("next: `patina run garden`\n"), "{out}");
    let (code, out, err) = patina(&["run", "garden", "--ticks", "2"]);
    assert_eq!(
        (code, out.as_str()),
        (0, "hello from a new toy project\ntick 1\ntick 2\n"),
        "{err}"
    );
    let (code, _, err) = patina(&["new", "garden", "--host", "toy"]);
    assert_eq!(code, 2);
    assert!(
        err.starts_with("patina: garden is a folder that already holds files"),
        "{err}"
    );
}
