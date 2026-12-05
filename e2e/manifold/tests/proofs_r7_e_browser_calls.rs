//! The call bench in the browser (`bench/browser-calls`, decision-proofs, unit
//! r7/proofs-4, fork E): what a call between two Patina mods through a trait costs in
//! browser singleplayer, measured by the bench's own runner (`calls.mjs`) on the
//! engine's test game with the bench's mods baked, as `call_costs.rs` measures it
//! natively.
//!
//! - `what_a_call_through_a_trait_costs_in_the_browser`: the bench's page is built in
//!   the web tree (`bench/browser-calls/build-web.sh`), `calls.mjs` boots it in
//!   headless Chromium and reads the server's ledger three windows apart, and the tree
//!   is given back its no-game page (`--restore`). Every trait caller's loop ran (the
//!   runner fails otherwise), and the summary prints a call's cost through the trait,
//!   storing and answering. It prints the numbers and gates nothing on them.
//!
//! A release gate (`release-gates.sh`): it needs the web tree `e2e/browser/build-bundle.sh`
//! builds from the linked engine, Node and Chromium, and the machine to itself.

mod browser_support;
mod support;

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

use browser_support::web_engine;
use support::repo;

/// Run `bench/browser-calls/build-web.sh` with `args`.
fn build_web(args: &[&str]) {
    let status = Command::new("bash")
        .arg(repo().join("bench/browser-calls/build-web.sh"))
        .args(args)
        .status()
        .expect("bash runs");
    assert!(status.success(), "build-web.sh {args:?} failed");
}

/// The tree's no-game page given back, whatever the bench did.
struct Restore<'a>(&'a str);

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        build_web(&["--restore", self.0]);
    }
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn what_a_call_through_a_trait_costs_in_the_browser() {
    let tree = web_engine();
    let tree = tree.to_str().expect("a UTF-8 path");
    build_web(&[tree]);
    let _restore = Restore(tree);
    let mut node = Command::new("node")
        .arg(repo().join("bench/browser-calls/calls.mjs"))
        .arg(tree)
        .stdout(Stdio::piped())
        .spawn()
        .expect("node runs");
    let out = BufReader::new(node.stdout.take().unwrap());
    let mut summary = None;
    let mut passed = false;
    for line in out.lines() {
        let line = line.unwrap();
        println!("{line}");
        if line == "calls: PASS" {
            passed = true;
        }
        if let Some(json) = line.strip_prefix("CALLS ")
            && json.contains("\"summary\":true")
        {
            summary = Some(serde_json::from_str::<serde_json::Value>(json).unwrap());
        }
    }
    assert!(node.wait().unwrap().success(), "calls.mjs failed");
    assert!(passed, "the runner passed: every trait caller's loop ran");
    let summary = summary.expect("the runner printed its summary");
    for what in ["storeUs", "answerUs", "loopUsPerRun"] {
        let v = summary["trait"][what]
            .as_f64()
            .unwrap_or_else(|| panic!("a call through the trait, {what}: {summary}"));
        assert!(v.is_finite(), "{what}: {v}");
        eprintln!("browser, through the trait: {what} = {v}");
    }
    assert!(
        summary["trait"]["loopUsPerRun"].as_f64().unwrap() > 0.0,
        "the loop took time: {summary}"
    );
}
