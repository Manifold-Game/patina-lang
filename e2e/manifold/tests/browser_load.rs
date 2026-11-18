//! Rung 15, stage 4: the example mods with predicted or client code, published by
//! `patina publish` with the engine's packer, loaded by the browser client's own
//! delivered-mod path in headless Chromium (`e2e/browser/load.mjs`): the archive read
//! as a server's browser artifact, its summary checked against its component, the jco
//! glue generated from the component in the page's worker, and the component
//! instantiated (metered, NaN-canonicalised). Each loads cold, and again in the same
//! page from the glue it cached. Muted (`--mute-audio`, `?mute=1`), in a browser
//! profile of its own.
//!
//! A release gate (`release-gates.sh`): it needs the engine's web bundle, built from
//! the linked engine's HEAD by `e2e/browser/build-bundle.sh` (`PATINA_WEB_ENGINE` names
//! the tree, by default the repository's `target/web-engine`), and Node, as the
//! engine's own browser gates do. The load's times are printed (stage 7 gates them).

mod browser_support;
mod publish_support;
mod support;

use std::path::PathBuf;

use browser_support::web_engine;
use publish_support::{EXAMPLES, publish};
use support::repo;

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn each_published_mod_loads_in_the_browser() {
    let tree = web_engine();
    let tmp = tempfile::tempdir().unwrap();
    let mods: Vec<PathBuf> = EXAMPLES
        .iter()
        .map(|e| publish(tmp.path(), e).1.path)
        .collect();
    let out = std::process::Command::new("node")
        .arg(repo().join("e2e/browser/load.mjs"))
        .arg(&tree)
        .args(&mods)
        .output()
        .expect("node runs");
    let stdout = String::from_utf8_lossy(&out.stdout);
    eprintln!("{}", String::from_utf8_lossy(&out.stderr));
    eprintln!("{stdout}");
    assert!(out.status.success(), "the browser load failed");
    let loads: Vec<serde_json::Value> = stdout
        .lines()
        .filter_map(|l| l.strip_prefix("LOAD "))
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(loads.len(), EXAMPLES.len());
    for (example, load) in EXAMPLES.iter().zip(&loads) {
        let id = example.id;
        assert_eq!(load["pageErrors"], serde_json::json!([]), "{id}: {load}");
        let passes = load["loads"].as_array().unwrap();
        let (cold, warm) = (&passes[0], &passes[1]);
        for pass in [cold, warm] {
            assert_eq!(pass["loaded"].as_str(), Some(id), "{id}: {pass}");
            assert!(pass["error"].is_null(), "{id}: {pass}");
        }
        // The cold load generates the glue in one worker; the warm one takes the
        // page's cached glue and starts none.
        assert_eq!(cold["glueWorkers"], 1, "{id}: {cold}");
        assert_eq!(warm["glueWorkers"], 0, "{id}: {warm}");
        eprintln!(
            "load: {id}: {} B, cold {} ms, warm {} ms",
            load["bytes"], cold["ms"], warm["ms"]
        );
    }
}
