//! Rung 15, stage 5: the grapple and its rope run in the browser host. The session is
//! staged here and run by `e2e/browser/grapple.mjs` through the engine's own test
//! browser (`crates/manifold-host-web/e2e/test-browser.mjs`), as the engine's gate
//! `assert-delivered-client-code.mjs` runs its probes: the engine's harness host
//! (`canary-mp-host`) in a development session with the published mods installed, and
//! headless, muted Chromium pages on the no-game bundle that join it, every mod
//! delivered to them. The pages render (WebGPU on SwiftShader, as the engine's gate):
//! a page that draws nothing poses no model, and a socket then resolves at the body's
//! root.
//!
//! What it stages: the grapple with its rope, published by `patina publish` through
//! the engine's packer, every parity case compared; the base
//! stand-ins; and `patina-e2e-browser`, a data pack whose body every player joins as
//! (it depends on the host game, whose designation it replaces), carrying the grapple
//! and the rope, and the engine's fixture stand-in model with a `hand_r` socket off
//! its root. The host game's own mods come from `e2e/browser/build-bundle.sh`.
//!
//! What `grapple.mjs` checks (`specs/rung-15.md` 1.5): the presser's page predicts the
//! pull with nothing undone, diverged or reported; its frame holds a rope from its
//! posed hand to the anchor while held, and none after release; an observer's page
//! draws the presser's rope to the same anchor from the presser's hand.
//!
//! A release gate: it needs `e2e/browser/build-bundle.sh` (`PATINA_WEB_ENGINE`, by
//! default the repository's `target/web-engine`), Node and the engine's test browser.

mod browser_support;
mod publish_support;
mod support;

use browser_support::{PACK, body_pack, pack_data, web_engine};
use publish_support::{EXAMPLES, publish, standins};
use support::repo;

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn the_grapple_and_its_rope_run_in_the_browser() {
    let tree = web_engine();
    let tmp = tempfile::tempdir().unwrap();
    let stage = tmp.path().join("stage");
    std::fs::create_dir_all(&stage).unwrap();
    let grapple = EXAMPLES.iter().find(|e| e.id == "patina-grapple").unwrap();
    let (_, published, _) = publish(tmp.path(), grapple);
    std::fs::copy(&published.path, stage.join("patina-grapple.mod")).unwrap();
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

    let status = std::process::Command::new("node")
        .arg(repo().join("e2e/browser/grapple.mjs"))
        .arg(&tree)
        .arg(&stage)
        .status()
        .expect("node runs");
    assert!(status.success(), "e2e/browser/grapple.mjs failed");
}
