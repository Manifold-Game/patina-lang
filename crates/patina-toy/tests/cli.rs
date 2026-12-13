//! The core's `patina` on the example project: a counter whose `saved` count carries on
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

/// The core's `patina` with `args`: its exit code and what it printed.
fn toy(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_patina"))
        .args(args)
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
