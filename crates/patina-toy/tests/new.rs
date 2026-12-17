//! `patina new`: the toy's program makes a project from its template, in a new or empty
//! folder, named by the folder or `--name`, and the project it made checks and runs.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A fresh folder for test `name`, holding nothing.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("patina-toy-new-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The toy's program with `args`, in folder `cwd`, as the front-end runs it: its exit
/// code and what it printed.
fn toy(cwd: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_patina-toy"))
        .args(args)
        .current_dir(cwd)
        .env("PATINA_PROGRAM", "patina")
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

#[test]
fn new_makes_a_project_that_checks_and_runs() {
    let root = scratch("makes");
    let (code, out, err) = toy(&root, &["new", "garden"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        out,
        "made the toy project \"garden\" in garden\n  garden/patina.toml\n  garden/scripts/main.pta\nnext: `patina run garden`\n"
    );
    let dir = root.join("garden");
    assert_eq!(
        std::fs::read_to_string(dir.join("patina.toml")).unwrap(),
        "[package]\nname = \"garden\"\nhost = \"toy\"\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("scripts/main.pta")).unwrap(),
        patina_toy::new::TEMPLATE
    );
    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");
    // What it made checks, and runs: `on start`, then a line each tick.
    let (code, out, err) = toy(&root, &["check", "garden"]);
    assert_eq!(
        (code, out.as_str()),
        (0, "garden: 1 script checked\n"),
        "{err}"
    );
    let (code, out, err) = toy(&root, &["run", "garden"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        out,
        "hello from a new toy project\ntick 1\ntick 2\ntick 3\n"
    );
    // The template is formatted as `patina fmt` would.
    let (code, _, err) = toy(&root, &["fmt", "--check", "garden/scripts/main.pta"]);
    assert_eq!(code, 0, "{err}");
}

#[test]
fn new_takes_an_empty_folder_and_a_nested_path() {
    let root = scratch("empty");
    std::fs::create_dir_all(root.join("here")).unwrap();
    let (code, out, err) = toy(&root.join("here"), &["new", "."]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("made the toy project \"here\" in ."), "{out}");
    assert!(out.ends_with("next: `patina run .`\n"), "{out}");
    assert!(root.join("here/scripts/main.pta").is_file());
    let (code, _, err) = toy(&root, &["new", "games/kart"]);
    assert_eq!(code, 0, "{err}");
    assert!(
        std::fs::read_to_string(root.join("games/kart/patina.toml"))
            .unwrap()
            .contains("name = \"kart\"")
    );
}

#[test]
fn new_refuses_a_folder_that_holds_files() {
    let root = scratch("full");
    let dir = root.join("garden");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("notes.txt"), "mine").unwrap();
    let (code, out, err) = toy(&root, &["new", "garden"]);
    assert_eq!(code, 2);
    assert_eq!(out, "");
    assert!(
        err.starts_with(
            "patina: garden is a folder that already holds files: `new` makes a project only in a new or empty folder"
        ),
        "{err}"
    );
    assert!(!dir.join("patina.toml").exists());
    assert!(!dir.join("scripts").exists());
    // A file is no folder.
    let (code, _, err) = toy(&root, &["new", "garden/notes.txt"]);
    assert_eq!(code, 2);
    assert!(err.contains("there is a file there, not a folder"), "{err}");
    // A folder is needed.
    let (code, _, err) = toy(&root, &["new"]);
    assert_eq!(code, 2);
    assert!(err.contains("`new` needs the project's folder"), "{err}");
}

#[test]
fn new_refuses_a_name_the_toy_does_not_take() {
    let root = scratch("names");
    let (code, _, err) = toy(&root, &["new", "My Game"]);
    assert_eq!(code, 2);
    assert!(
        err.contains("\"My Game\", the folder's name, can't be the project's name: a toy project's name is a lowercase word"),
        "{err}"
    );
    assert!(
        err.contains("`patina new \"My Game\" --name my-game`"),
        "{err}"
    );
    assert!(!root.join("My Game").exists());
    let (code, _, err) = toy(&root, &["new", "x", "--name", "Bad"]);
    assert_eq!(code, 2);
    assert!(err.contains("\"Bad\" can't be a project's name"), "{err}");
    assert!(!root.join("x").exists());
    // `--name` names it whatever the folder is called.
    let (code, out, err) = toy(&root, &["new", "My Game", "--name", "my-game"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.ends_with("next: `patina run \"My Game\"`\n"), "{out}");
    assert!(
        std::fs::read_to_string(root.join("My Game/patina.toml"))
            .unwrap()
            .contains("name = \"my-game\"")
    );
    let (code, _, err) = toy(&root, &["run", "My Game"]);
    assert_eq!(code, 0, "{err}");
}

#[test]
fn a_project_whose_name_the_toy_does_not_take_is_refused() {
    let root = scratch("badname");
    let (code, _, err) = toy(&root, &["new", "garden"]);
    assert_eq!(code, 0, "{err}");
    std::fs::write(
        root.join("garden/patina.toml"),
        "[package]\nname = \"My Garden\"\nhost = \"toy\"\n",
    )
    .unwrap();
    let (code, _, err) = toy(&root, &["check", "garden"]);
    assert_eq!(code, 2);
    assert!(
        err.contains("\"My Garden\" can't be the project's name")
            && err.contains("rename it: `name = \"my-garden\"`, say"),
        "{err}"
    );
}

#[test]
fn names_and_their_suggestions() {
    use patina_toy::new::{suggested_name, valid_name};
    for good in ["garden", "my-game", "a1_b", "x"] {
        assert!(valid_name(good), "{good}");
    }
    for bad in [
        "",
        "Garden",
        "1st",
        "-x",
        "_x",
        "my game",
        "a.b",
        &"a".repeat(65),
    ] {
        assert!(!valid_name(bad), "{bad}");
    }
    assert_eq!(suggested_name("My Game").as_deref(), Some("my-game"));
    assert_eq!(
        suggested_name("  2 Cool!! Kart ").as_deref(),
        Some("cool-kart")
    );
    assert_eq!(suggested_name("日本"), None);
}
