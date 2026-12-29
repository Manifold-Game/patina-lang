//! The toy's program, `patina-toy`, on the example project: a counter whose `saved` count carries on
//! from one run to the next, and the host that claims it by its `patina.toml`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The example, copied to a folder of its own, so its runs keep their store there.
fn counter(name: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../hosts/toy/examples/counter");
    let dir = std::env::temp_dir().join(format!("patina-toy-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::copy(from.join("patina.toml"), dir.join("patina.toml")).unwrap();
    std::fs::copy(
        from.join("scripts/counter.pta"),
        dir.join("scripts/counter.pta"),
    )
    .unwrap();
    dir
}

/// The toy's program with `args`, as the front-end `patina` runs it (so its messages
/// name `patina`): its exit code and what it printed.
fn toy(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_patina-toy"))
        .args(args)
        .env("PATINA_PROGRAM", "patina")
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn the_counter_saves_its_count_between_runs() {
    let dir = counter("runs");
    let d = dir.to_str().unwrap();
    let (code, first, err) = toy(&["run", d, "Counter.total"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        first,
        "starting at 0\ntick 1: count 1\ntick 2: count 2\nevery other tick\n\
         tick 3: count 3\n= 3\nstore Counter--version = 1\nstore Counter.count = 3\n"
    );
    let (_, second, _) = toy(&["run", d, "Counter.total", "--ticks", "1"]);
    assert_eq!(
        second,
        "starting at 3\ntick 1: count 4\n= 4\nstore Counter--version = 1\nstore Counter.count = 4\n"
    );
    let (_, fresh, _) = toy(&["run", d, "--fresh", "--ticks", "0"]);
    assert_eq!(
        fresh,
        "starting at 0\nstore Counter--version = 1\nstore Counter.count = 0\n"
    );
}

#[test]
fn a_store_kept_when_only_whole_numbers_were_kept_still_loads() {
    let dir = counter("old-store");
    let d = dir.to_str().unwrap();
    std::fs::create_dir_all(dir.join("target")).unwrap();
    std::fs::write(
        dir.join("target/store.txt"),
        "Counter--version = 1\nCounter.count = 41\n",
    )
    .unwrap();
    let (code, out, err) = toy(&["run", d, "Counter.total", "--ticks", "1"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        out,
        "starting at 41\ntick 1: count 42\n= 42\nstore Counter--version = 1\nstore Counter.count = 42\n"
    );
    // A whole number is still kept as one.
    let kept = std::fs::read_to_string(dir.join("target/store.txt")).unwrap();
    assert_eq!(kept, "Counter--version = 1\nCounter.count = 42\n");
}

/// A project of the toy whose one script is `script`, in a folder of its own.
fn project(name: &str, script: &str) -> PathBuf {
    let dir = counter(name);
    std::fs::write(dir.join("scripts/counter.pta"), script).unwrap();
    dir
}

#[test]
fn saved_vars_of_other_types_carry_between_runs_and_across_a_change_of_type() {
    let first = "actor Ruler {
    saved var height = 0cm
    saved var ratio = 0.0
    saved var name = \"nobody\"
    saved var marks: [int] = []
    saved var level = 0

    on start {
        print(\"{name} has {marks.count} marks\")
        height = 175cm
        ratio = 0.1 + 0.2
        name = \"Ada\"
        marks.add(marks.count)
        level = 7
    }
}
";
    let dir = project("types", first);
    let d = dir.to_str().unwrap();
    let (code, out, err) = toy(&["run", d, "--ticks", "0"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("nobody has 0 marks\n"), "{out}");
    let (_, out, _) = toy(&["run", d, "--ticks", "0"]);
    assert!(out.starts_with("Ada has 1 marks\n"), "{out}");
    assert!(out.contains("store Ruler.height = 1.75 m\n"), "{out}");
    assert!(
        out.contains("store Ruler.ratio = 0.30000000000000004\n"),
        "{out}"
    );
    assert!(out.contains("store Ruler.name = \"Ada\"\n"), "{out}");
    let kept = std::fs::read_to_string(dir.join("target/store.txt")).unwrap();
    assert!(kept.contains("Ruler.level = 7\n"), "{kept}");
    assert!(kept.contains("Ruler.name = bytes "), "{kept}");

    // The next build makes `level` a float, which takes the whole number kept, and
    // `name` a number, which can't take the text kept, so it starts again.
    let second = "actor Ruler {
    saved var height = 0cm
    saved var ratio = 0.0
    saved var name = 0
    saved var marks: [int] = []
    saved var level = 0.0

    fn yes(b: bool) -> string {
        if b {
            return \"yes\"
        }
        return \"no\"
    }

    on start {
        print(\"level {level}, name {name}, marks {marks.count}\")
        print(\"height {yes(height == 175cm)}, exact ratio {yes(ratio == 0.1 + 0.2)}\")
    }
}
";
    std::fs::write(dir.join("scripts/counter.pta"), second).unwrap();
    let (code, out, err) = toy(&["run", d, "--ticks", "0"]);
    assert_eq!(code, 0, "{err}");
    assert!(
        out.starts_with("level 7.0, name 0, marks 2\nheight yes, exact ratio yes\n"),
        "{out}"
    );
}

#[test]
fn check_build_and_a_mistake() {
    let dir = counter("check");
    let d = dir.to_str().unwrap();
    assert_eq!(toy(&["check", d]).1, "counter: 1 script checked\n");
    let (code, built, _) = toy(&["build", d]);
    assert_eq!(code, 0);
    assert!(built.starts_with("counter: built "), "{built}");
    assert!(dir.join("target/counter.wasm").is_file());

    std::fs::write(
        dir.join("scripts/counter.pta"),
        "actor Counter {\n    saved var count = 0\n    on tick {\n        count = \"no\"\n    }\n}\n",
    )
    .unwrap();
    let (code, _, err) = toy(&["check", d]);
    assert_eq!(code, 1);
    assert!(err.starts_with("scripts/counter.pta:4:"), "{err}");

    let (code, _, err) = toy(&["run", "--host", "manifold", d]);
    assert_eq!(code, 2);
    assert!(err.contains("no host `manifold` (it has: toy)"), "{err}");
}

#[test]
fn interface_check_reads_a_hand_written_interface() {
    let dir = std::env::temp_dir().join(format!("patina-toy-iface-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let good = dir.join("belts.pta");
    std::fs::write(
        &good,
        "patina-interface 4 producer=cargo-mod/0.3.1 edition=2026 ns=belts\npub actor Belt {\n    @computes_only pub fn fast() -> int\n}\n",
    )
    .unwrap();
    let (code, out, err) = toy(&["interface", "check", good.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    assert!(
        out.ends_with("the interface of `belts` reads clean\n"),
        "{out}"
    );
    let (code, _, err) = toy(&[
        "interface",
        "check",
        good.to_str().unwrap(),
        "--mod",
        "Bad Id",
    ]);
    assert!(
        code != 0 && err.contains("`Bad Id` can't be a mod's id"),
        "{err}"
    );
    let bad = dir.join("code.pta");
    std::fs::write(
        &bad,
        "patina-interface 4 producer=cargo-mod/0.3.1 edition=2026 ns=belts\npub actor Belt {\n    pub fn fast() -> int => 2\n}\n",
    )
    .unwrap();
    let (code, _, err) = toy(&[
        "interface",
        "check",
        bad.to_str().unwrap(),
        "--mod",
        "belts",
    ]);
    assert_eq!(code, 1);
    assert!(
        err.contains("code.pta:3:") && err.contains("P0239"),
        "{err}"
    );
}

#[test]
fn a_project_of_several_mods_runs_them_together() {
    let program =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/mods/find_trait.pta");
    let dir = std::env::temp_dir().join(format!("patina-toy-mods-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(
        dir.join("patina.toml"),
        "[package]\nname = \"lamps\"\nhost = \"toy\"\n",
    )
    .unwrap();
    std::fs::copy(&program, dir.join("scripts/mods.pta")).unwrap();
    let d = dir.to_str().unwrap();
    let (code, out, err) = toy(&["check", d]);
    assert_eq!(
        (code, out.as_str()),
        (0, "lamps: 3 mods checked\n"),
        "{err}"
    );
    let (code, out, err) = toy(&["run", d, "lamps::Panel.names", "--ticks", "0"]);
    assert_eq!(code, 0, "{err}");
    let want = std::fs::read_to_string(program.with_extension("out")).unwrap();
    assert_eq!(out, want.replace("\r\n", "\n"));
}

#[test]
fn run_says_in_words_what_a_function_gave_back_that_is_no_int() {
    let dir = counter("answers");
    std::fs::write(
        dir.join("scripts/counter.pta"),
        "actor Counter {\n    on start {\n        print(\"hi\")\n    }\n    fn name() -> string {\n        return \"Ada\"\n    }\n    fn count() -> int {\n        return 3\n    }\n}\n",
    )
    .unwrap();
    let d = dir.to_str().unwrap();
    let (code, out, err) = toy(&["run", d, "Counter.name", "--ticks", "0"]);
    assert_eq!(code, 0, "{err}");
    assert!(!out.contains("= 0"), "{out}");
    assert!(
        out.contains(
            "Counter.name gave back a string, and `patina run` shows only an int a function gives back: to see it, print it from the script: `print(\"{name()}\")`"
        ),
        "{out}"
    );
    let (_, out, _) = toy(&["run", d, "Counter.count", "--ticks", "0"]);
    assert!(out.contains("= 3\n"), "{out}");
    // A handler gives nothing back, and no `=` line says it did.
    let (_, out, _) = toy(&["run", d, "Counter.start", "--ticks", "0"]);
    assert!(!out.contains("= "), "{out}");
}

#[test]
fn a_missing_folder_is_said_plainly_with_one_kind_of_slash() {
    let (code, _, err) = toy(&["check", "no/such/folder"]);
    assert_ne!(code, 0);
    assert_eq!(
        err.trim_end(),
        "patina: no/such/folder/patina.toml: no such folder or file"
    );
}

#[test]
fn run_on_its_own_it_is_named_patina_toy() {
    let out = Command::new(env!("CARGO_BIN_EXE_patina-toy"))
        .args(["check", "no/such/folder"])
        .env_remove("PATINA_PROGRAM")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.starts_with("patina-toy: no/such/folder/patina.toml"),
        "{err}"
    );
}

#[test]
fn it_describes_itself_to_the_front_end() {
    let out = Command::new(env!("CARGO_BIN_EXE_patina-toy"))
        .arg("--describe")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(text.lines().count(), 1, "{text}");
    let d: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(d["patina-host"], patina_cli::HOST_PROTOCOL);
    assert_eq!(d["id"], "toy");
    assert!(
        d["version"]
            .as_str()
            .unwrap()
            .starts_with("host toy (contract "),
        "{d}"
    );
    assert_eq!(d["manifests"], serde_json::json!([]));
    assert!(
        d["usage"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("check [<dir>]")),
        "{d}"
    );
}

/// The toy's program with `args`, run in folder `cwd`.
fn toy_in(cwd: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_patina-toy"))
        .args(args)
        .current_dir(cwd)
        .env("PATINA_PROGRAM", "patina")
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn with_no_folder_the_project_is_the_one_around_the_current_folder() {
    let dir = counter("here");
    let scripts = dir.join("scripts");
    let (code, out, err) = toy_in(&scripts, &["check"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "counter: 1 script checked\n");
    let (code, _, err) = toy_in(&scripts, &["build"]);
    assert_eq!(code, 0, "{err}");
    assert!(dir.join("target").join("counter.wasm").is_file());
    // A script names its project too.
    let (code, _, err) = toy(&["check", scripts.join("counter.pta").to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    // Outside any project, it says so.
    let outside = std::env::temp_dir().join(format!("patina-toy-outside-{}", std::process::id()));
    std::fs::create_dir_all(&outside).unwrap();
    let (code, _, err) = toy_in(&outside, &["check"]);
    assert_eq!(code, 2);
    assert!(err.contains("no toy project in"), "{err}");
    assert!(err.contains("or run this inside one"), "{err}");
}

#[test]
fn run_takes_an_entry_with_no_folder() {
    let dir = counter("entry");
    // The first argument is no file or folder here, so it is the entry.
    let (code, out, err) = toy_in(
        &dir.join("scripts"),
        &["run", "Counter.total", "--ticks", "1"],
    );
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        out,
        "starting at 0\ntick 1: count 1\n= 1\nstore Counter--version = 1\nstore Counter.count = 1\n"
    );
    // A folder that is there is the project, and the entry follows it.
    let (code, out, err) = toy_in(&dir, &["run", ".", "Counter.total", "--ticks", "0"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("= 1\n"), "{out}");
    // The project comes first, or not at all.
    let (code, _, err) = toy_in(&dir, &["run", "Counter.total", "."]);
    assert_eq!(code, 2);
    assert!(err.contains("`run` doesn't take `.`"), "{err}");
}

#[test]
fn a_run_past_the_hosts_limits_says_which() {
    for (name, body, why) in [
        (
            "deep",
            "    fn f(n: int) -> int => f(n + 1) + 1\n    on start {\n        print(\"{f(0)}\")\n    }",
            "calls nested too deep",
        ),
        (
            "big",
            "    on start {\n        var s = \"aaaaaaaaaaaaaaaa\"\n        for i in 1..40 { s = \"{s}{s}\" }\n        print(\"{s.length}\")\n    }",
            "used all the memory it may",
        ),
    ] {
        let dir = project(name, &format!("actor A {{\n{body}\n}}\n"));
        let (code, out, err) = toy(&["run", dir.to_str().unwrap(), "--ticks", "0"]);
        assert_eq!(code, 1, "{out}{err}");
        assert!(
            out.contains("! fault in A.start: ") && out.contains(why),
            "{out}{err}"
        );
    }
}

/// Two handlers that raise each other's events never end, though each run of theirs
/// does: the toy stops handing them on, and what they did is kept.
#[test]
fn events_that_raise_each_other_without_end_are_stopped() {
    let dir = project(
        "endless",
        "actor A {\n    saved var hit = false\n    event ping\n    event pong\n    on start { emit ping }\n    \
         on ping {\n        hit = true\n        emit pong\n    }\n    on pong { emit ping }\n}\n",
    );
    let (code, out, err) = toy(&["run", dir.to_str().unwrap(), "--ticks", "0"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        out.starts_with("! fault in the events a run raised led to a hundred thousand more")
            && out.contains("A.hit = true"),
        "{out}{err}"
    );
}

#[test]
fn a_hidden_folders_scripts_are_passed_over() {
    let dir = project("hidden", "actor A {\n    on start { print(\"one\") }\n}\n");
    let kept = dir.join("scripts/.history");
    std::fs::create_dir_all(&kept).unwrap();
    std::fs::write(kept.join("a.pta"), "actor A { }\n").unwrap();
    let (code, out, err) = toy(&["check", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}{err}");
}
