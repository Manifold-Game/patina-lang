//! `patina fmt` as a command: rewriting, `--check` and its exit codes, standard input.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const FORMATTED: &str = "component C {\n    let a = 1\n}\n";
const UNFORMATTED: &str = "component C {\n  let a=1\n}\n";
const BROKEN: &str = "component C {\n    let = 1\n}\n";

fn patina() -> Command {
    Command::new(env!("CARGO_BIN_EXE_patina"))
}

/// A fresh folder for one test.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("patina-fmt-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scripts/nested")).unwrap();
    std::fs::create_dir_all(dir.join("target")).unwrap();
    dir
}

#[test]
fn check_lists_what_would_change_and_writes_nothing() {
    let dir = folder("check");
    std::fs::write(dir.join("scripts/good.pta"), FORMATTED).unwrap();
    std::fs::write(dir.join("scripts/nested/bad.pta"), UNFORMATTED).unwrap();
    // Under `target/`: never looked at.
    std::fs::write(dir.join("target/skip.pta"), UNFORMATTED).unwrap();
    let out = patina()
        .args(["fmt", "--check"])
        .arg(&dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(
        stdout.contains("bad.pta:2: not formatted\n  -  let a=1\n  +    let a = 1\n"),
        "{stdout}"
    );
    assert!(
        !stdout.contains("good.pta") && !stdout.contains("skip.pta"),
        "{stdout}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("scripts/nested/bad.pta")).unwrap(),
        UNFORMATTED
    );
    // All formatted: 0.
    let out = patina()
        .args(["fmt", "--check"])
        .arg(dir.join("scripts/good.pta"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_that_does_not_parse_is_left_alone_and_said() {
    let dir = folder("broken");
    std::fs::write(dir.join("scripts/broken.pta"), BROKEN).unwrap();
    std::fs::write(dir.join("scripts/bad.pta"), UNFORMATTED).unwrap();
    let out = patina().args(["fmt"]).arg(&dir).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains("broken.pta:2:9: not formatted, it has a syntax error"),
        "{stderr}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("scripts/broken.pta")).unwrap(),
        BROKEN
    );
    // The other file is still formatted.
    assert_eq!(
        std::fs::read_to_string(dir.join("scripts/bad.pta")).unwrap(),
        FORMATTED
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rewriting_formats_in_place() {
    let dir = folder("write");
    let file = dir.join("scripts/bad.pta");
    std::fs::write(&file, UNFORMATTED).unwrap();
    let out = patina().args(["fmt"]).arg(&file).output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), FORMATTED);
    assert!(String::from_utf8_lossy(&out.stderr).contains("1 of 1 reformatted"));
    // No temporary file left beside it.
    let left: Vec<_> = std::fs::read_dir(dir.join("scripts"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(left.len(), 2, "{left:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn standard_input_to_standard_output() {
    let mut child = patina()
        .args(["fmt", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(UNFORMATTED.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), FORMATTED);
}

#[test]
fn fmt_needs_no_engine() {
    let dir = folder("noengine");
    std::fs::write(dir.join("scripts/good.pta"), FORMATTED).unwrap();
    let out = patina()
        .args(["fmt", "--check"])
        .arg(&dir)
        .env_remove("PATINA_MANIFOLD_ENGINE")
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
