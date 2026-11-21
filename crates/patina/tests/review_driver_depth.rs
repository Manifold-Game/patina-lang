//! Call K for the command line: `patina check` and `patina build` run the compiler
//! on a thread with a stack of a size the code names (`patina::driver::BUILD_STACK`),
//! and code nested as deep as the language allows fits in it, in a debug build,
//! through every stage: parser, checker, lowering, the backend's link, the encoder.
//! Deeper than the limit is an error at the place, not a crash.
//!
//! These run the real `patina` binary on a mod folder in the system's temp folder. A
//! regression is a stack overflow, which ends the child process: the test then
//! reports its exit status.

mod review_driver_support;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use patina_syntax::MAX_NESTING;
use review_driver_support::engine;

/// How deep the shapes nest: just under [`MAX_NESTING`], leaving the levels a body
/// and a statement already use (as the stages' own depth tests do).
const DEEP: usize = MAX_NESTING - 8;

fn component(body: &str, waits: bool) -> String {
    let (go, start) = if waits {
        (
            format!("    fn go() {{\n        {body}\n    }}\n"),
            "running = start go()".to_string(),
        )
    } else {
        (String::new(), body.to_string())
    };
    format!(
        "enum Phase {{ a, b }}
component Deep {{
    sync var n = 0
    var phase = Phase.a
    var running: Task? = none
{go}    on use(other) {{
        {start}
    }}
}}
"
    )
}

/// `levels` blocks, each opened by `open` on a line of its own, around `inner`.
fn nested(open: &str, levels: usize, inner: &str) -> String {
    format!(
        "{}{inner}\n{}",
        format!("{open}\n").repeat(levels),
        "}\n".repeat(levels)
    )
}

/// A mod folder holding one script, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, script: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("patina-depth-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(
            dir.join("mod.toml"),
            "[package]\nid = \"deep\"\nwasm = \"deep.component.wasm\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("scripts/deep.pta"), script).unwrap();
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn patina(cmd: &str, dir: &Path, engine: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_patina"))
        .arg(cmd)
        .arg(dir)
        .arg("--engine")
        .arg(engine)
        .output()
        .expect("the patina binary runs")
}

fn said(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// `patina check` and `patina build` of `script` both succeed.
fn builds(name: &str, script: String) {
    let Some(engine) = engine() else { return };
    let folder = Folder::new(name, &script);
    for cmd in ["check", "build"] {
        let out = patina(cmd, &folder.0, &engine);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{name}: `patina {cmd}` at {DEEP} levels: {:?}\n{}",
            out.status,
            said(&out).chars().take(600).collect::<String>()
        );
        assert!(said(&out).contains("patina: built deep"), "{}", said(&out));
    }
    assert!(folder.0.join("deep.component.wasm").is_file());
}

#[test]
fn a_long_sum() {
    let terms = vec!["n"; DEEP].join(" + ");
    builds("sum", component(&format!("n = {terms}"), false));
}

#[test]
fn nested_ifs() {
    builds(
        "if",
        component(&nested("if n >= 0 {", DEEP, "n += 1"), false),
    );
}

#[test]
fn nested_loops() {
    builds(
        "while",
        component(&nested("while n < 3 {\nn += 1", DEEP, "n += 1"), false),
    );
}

#[test]
fn nested_matches() {
    let body = format!(
        "{}n += 1\n{}",
        "match phase {\n.a => { n += 1 }\n.b => {\n".repeat(DEEP / 2),
        "}\n}\n".repeat(DEEP / 2)
    );
    builds("match", component(&body, false));
}

#[test]
fn nested_ifs_in_a_function_that_waits() {
    builds(
        "if-waits",
        component(&nested("if n >= 0 {\nwait 1s", DEEP, "n += 1"), true),
    );
}

#[test]
fn nested_loops_in_a_function_that_waits() {
    builds(
        "while-waits",
        component(&nested("while n < 3 {\nwait 1s", DEEP, "n += 1"), true),
    );
}

#[test]
fn deeper_than_the_limit_is_an_error_not_a_crash() {
    let Some(engine) = engine() else { return };
    let script = component(&nested("if n >= 0 {", MAX_NESTING + 40, "n += 1"), false);
    let folder = Folder::new("too-deep", &script);
    for cmd in ["check", "build"] {
        let out = patina(cmd, &folder.0, &engine);
        let text = said(&out);
        assert_eq!(out.status.code(), Some(1), "{:?}\n{text}", out.status);
        // Its own code since 2026-11-21 (P0101 before).
        assert!(text.contains("error[P0102]"), "{text}");
        assert!(text.contains("nothing written"), "{text}");
    }
    assert!(!folder.0.join("deep.component.wasm").exists());
}

#[test]
fn the_build_thread_has_the_stack_the_stages_are_measured_against() {
    // Every host's (16 MiB, 1 MiB until 2026-11-21): each stage is held to a quarter
    // of it (`crates/patina-depth/tests/every_stage.rs`).
    assert_eq!(patina::driver::BUILD_STACK, patina_syntax::COMPILER_STACK);
    assert_eq!(patina_syntax::COMPILER_STACK, 16 * 1024 * 1024);
    assert_eq!(
        patina_syntax::STAGE_STACK * 4,
        patina_syntax::COMPILER_STACK
    );
}
