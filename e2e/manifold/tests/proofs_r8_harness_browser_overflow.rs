//! `int` arithmetic that overflows fails the run on the browser host as on a native one
//! (decision-proofs, unit r8/harness): `e2e/browser/overflow` bakes the mod
//! `patina-overflow`, whose world component adds past the largest int every second,
//! into the engine's test game in the web tree; `overflow.mjs` boots it in headless
//! Chromium (browser singleplayer: the server in the page's worker) and reads the
//! server's console as a player reads it.
//!
//! - `an_int_overflow_fails_the_run_on_the_browser_host`: `/scripts problems` tells the
//!   overflow, `+` at its line of `scripts/overflow.pta`, as
//!   `probes_server.rs::each_int_operator_overflows_as_a_fault` shows natively.
//!
//! It fails today, and is not a release gate until it passes: the browser's wasm
//! backend has no `recover` (manifold-wasm-host-core `backend.rs`, the trait's
//! default), so the overflow's trap disables the mod and, the mod being the game's,
//! halts the session before `/scripts problems` can be read (2026-12-05, laptop).
//! Run it by hand with `--ignored`: it needs the web tree
//! `e2e/browser/build-bundle.sh` builds from the linked engine, Node and Chromium.
//! The tree is given back its no-game page after (`build-web.sh --restore`).

mod browser_support;
mod support;

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

use browser_support::web_engine;
use support::repo;

fn build_web(args: &[&str]) {
    let status = Command::new("bash")
        .arg(repo().join("e2e/browser/overflow/build-web.sh"))
        .args(args)
        .status()
        .expect("bash runs");
    assert!(status.success(), "build-web.sh {args:?} failed");
}

/// The tree's no-game page given back, whatever the run did.
struct Restore<'a>(&'a str);

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        build_web(&["--restore", self.0]);
    }
}

#[test]
#[ignore = "needs the web tree; fails until the browser backend recovers a failed instance"]
fn an_int_overflow_fails_the_run_on_the_browser_host() {
    let tree = web_engine();
    let tree = tree.to_str().expect("a UTF-8 path");
    build_web(&[tree]);
    let _restore = Restore(tree);
    let mut node = Command::new("node")
        .arg(repo().join("e2e/browser/overflow/overflow.mjs"))
        .arg(tree)
        .stdout(Stdio::piped())
        .spawn()
        .expect("node runs");
    let out = BufReader::new(node.stdout.take().unwrap());
    let mut told = None;
    let mut passed = false;
    for line in out.lines() {
        let line = line.unwrap();
        println!("{line}");
        if line == "overflow: PASS" {
            passed = true;
        }
        if let Some(json) = line.strip_prefix("OVERFLOW ") {
            told = Some(serde_json::from_str::<serde_json::Value>(json).unwrap());
        }
    }
    assert!(node.wait().unwrap().success(), "overflow.mjs failed");
    assert!(passed, "a problem named the overflow");
    let told = told.expect("the runner printed the console's lines");
    let problems: Vec<&str> = told["problems"]
        .as_array()
        .expect("the problems' lines")
        .iter()
        .filter_map(|l| l.as_str())
        .collect();
    let source = std::fs::read_to_string(
        repo().join("e2e/browser/overflow/patina-overflow/scripts/overflow.pta"),
    )
    .unwrap();
    let at = format!(
        "overflow.pta:{}",
        support::line_of(&source, "kept = big + runs")
    );
    assert!(
        problems
            .iter()
            .any(|l| l.contains("`+` overflowed") || l.contains("overflowed")),
        "the run failed at the overflow: {problems:#?}"
    );
    assert!(
        problems.iter().any(|l| l.contains(&at)),
        "at its line, {at}: {problems:#?}"
    );
}
