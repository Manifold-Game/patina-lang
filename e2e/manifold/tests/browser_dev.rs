//! Rung 15, stage 6: a development session with a browser player. The grapple with
//! its rope is a dev mod (its folder, as `patina watch` builds it, names kept), served
//! by the engine's harness host in a development session; a headless, muted page on
//! the no-game page joins it (the engine's E3: a dev mod reaches a browser player). A
//! saved edit is built as `patina watch` builds each save (the driver's session over
//! the folder) and reloads the running session; the page takes it (the engine's E4:
//! the browser applies a code reload):
//!
//! - a saved edit to the rope's `on frame` (its sag, 0.15 to 0.4): the page's mod
//!   generation moves, and its frame draws the edit;
//! - a saved edit to the grapple's predicted press (its trace reaches a tenth of the
//!   range, 3 m, short of the floor it aims at, 5.2 m away): the page's generation
//!   moves again, and its next press predicts the new code: the press is predicted,
//!   it hits nothing and draws no rope, and nothing is undone or diverged (a page
//!   running the old code would predict a pull to the floor, and the server's answer
//!   would undo it).
//!
//! `e2e/browser/dev.mjs` drives the page and asks this test for each save on its
//! standard output (`SAVE <edit>`), answered on its standard input (`SAVED` or
//! `FAILED <errors>`). Two tests, release gates as stage 5's (they need what
//! `e2e/browser/build-bundle.sh` builds, and Node): the join
//! (`a_dev_mod_reaches_a_browser_player`, E3) and the reloads
//! (`its_saves_reload_in_the_browser`, E4).

mod browser_support;
mod publish_support;
mod support;

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use browser_support::{PACK, body_pack, pack_data, web_engine};
use publish_support::standins;
use support::{Session, copy_sources, repo};

/// The saves `dev.mjs` asks for: the script, the text it holds, and what replaces it.
const EDITS: &[(&str, &str, &str, &str)] = &[
    ("on-frame", "grapple_rope.pta", "sag: sag)", "sag: 0.4)"),
    (
        "press",
        "grapple.pta",
        "within: range,",
        "within: range / 10,",
    ),
];

/// The dev mod joined by a browser player: held, the grapple is predicted and the rope
/// drawn with the setting's sag, nothing undone or diverged, nothing reported.
#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn a_dev_mod_reaches_a_browser_player() {
    run_dev("join");
}

/// Then a saved edit to `on frame` and one to the predicted press reach the browser
/// player's copy: the page draws the first and predicts the second.
#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn its_saves_reload_in_the_browser() {
    run_dev("reload");
}

/// `dev.mjs` in `mode` (`join`: the dev mod reached the page; `reload`: and its saves).
fn run_dev(mode: &str) {
    let tree = web_engine();
    let tmp = tempfile::tempdir().unwrap();
    let stage = tmp.path().join("stage");
    std::fs::create_dir_all(&stage).unwrap();

    // The dev mod: the grapple's folder with the example's rope, built with its
    // names, as `patina watch` builds it.
    let dir = tmp.path().join("patina-grapple");
    copy_sources("patina-grapple", &dir);
    std::fs::copy(
        repo().join("examples/scripts/08-grapple/grapple_rope.pta"),
        dir.join("scripts/grapple_rope.pta"),
    )
    .unwrap();
    // Built on base-logic's Cooldown and base-player's Pull (ladder-on-base).
    let mut session = Session::open(
        &dir,
        &publish_support::deps_of(
            publish_support::EXAMPLES
                .iter()
                .find(|e| e.id == "patina-grapple")
                .unwrap(),
        ),
    );
    let grapple = session.file("grapple.pta");
    session
        .save("grapple.pta", &grapple)
        .expect("the grapple and its rope compile");

    pack_data(
        &standins().join("mod.toml"),
        &stage.join("base-standins.mod"),
    );
    // The base packs the grapple builds on, as a game installs them (ladder-on-base).
    publish_support::stage_base_packs(
        tmp.path(),
        publish_support::EXAMPLES
            .iter()
            .find(|e| e.id == "patina-grapple")
            .unwrap()
            .base,
        &stage,
    );
    let body = tmp.path().join(PACK);
    body_pack(&body);
    pack_data(&body.join("mod.toml"), &stage.join(format!("{PACK}.mod")));

    let mut node = Command::new("node")
        .arg(repo().join("e2e/browser/dev.mjs"))
        .arg(&tree)
        .arg(&stage)
        .arg(&dir)
        .arg(mode)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("node runs");
    let mut to_node = node.stdin.take().unwrap();
    let from_node = BufReader::new(node.stdout.take().unwrap());
    for line in from_node.lines() {
        let line = line.unwrap();
        println!("{line}");
        let Some(name) = line.strip_prefix("SAVE ") else {
            continue;
        };
        let (_, file, old, new) = EDITS
            .iter()
            .find(|(n, ..)| *n == name.trim())
            .unwrap_or_else(|| panic!("no edit `{name}`"));
        let text = session.file(file);
        assert!(text.contains(old), "{file} holds no `{old}`");
        let answer = match session.save(file, &text.replacen(old, new, 1)) {
            Ok(_) => "SAVED".to_string(),
            Err(errors) => format!("FAILED {}", errors.join(" | ")),
        };
        writeln!(to_node, "{answer}").unwrap();
    }
    assert!(node.wait().unwrap().success(), "e2e/browser/dev.mjs failed");
}
