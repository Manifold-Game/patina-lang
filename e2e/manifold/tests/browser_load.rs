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
//! engine's own browser gates do. Each mod is loaded seven times, each in a fresh page;
//! the gates hold the medians, and the page's bundle size.

mod browser_support;
mod publish_support;
mod support;

use std::path::PathBuf;

use browser_support::web_engine;
use publish_support::{EXAMPLES, publish};
use support::repo;

/// Loads of each mod, each in a fresh page: the gates hold their median.
const ROUNDS: usize = 7;

/// Rung 15's browser gates (`specs/rung-15.md` section 4), measured + 10%, rounded
/// down, on engine `fb49e9e168`, pinned to the gates' cores, the lease alone, the
/// highest of three runs' medians: each example's median load in a fresh page, cold
/// (its glue generated in the page's worker) and warm (from the page's cached glue),
/// in µs; and the page's own bundle (`manifold_host_web_bg.wasm`, the engine's: no
/// Patina mod adds to it), in bytes. Measured: the grapple 91,870 / 9,270 µs, the
/// frost staff 88,345 / 8,340 µs, the page 132,572,384 bytes.
const LOAD_GATES: &[(&str, u64, u64)] = &[
    ("patina-grapple", 101_057, 10_197),
    ("patina-frost", 97_179, 9_174),
];
const PAGE_BUNDLE_GATE: u64 = 145_829_622;

fn median(mut v: Vec<u64>) -> u64 {
    v.sort_unstable();
    v[v.len() / 2]
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn each_published_mod_loads_in_the_browser() {
    let tree = web_engine();
    let page =
        std::fs::metadata(tree.join("crates/manifold-host-web/web/pkg/manifold_host_web_bg.wasm"))
            .expect("the page's bundle")
            .len();
    let tmp = tempfile::tempdir().unwrap();
    let mods: Vec<PathBuf> = EXAMPLES
        .iter()
        .map(|e| publish(tmp.path(), e).1.path)
        .collect();
    let out = std::process::Command::new("node")
        .arg(repo().join("e2e/browser/load.mjs"))
        .arg(&tree)
        .args(&mods)
        .env("LOAD_ROUNDS", ROUNDS.to_string())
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
    assert_eq!(loads.len(), EXAMPLES.len() * ROUNDS);
    for example in EXAMPLES {
        let id = example.id;
        let (mut colds, mut warms) = (Vec::new(), Vec::new());
        for load in loads.iter().filter(|l| l["mod"] == format!("{id}.mod")) {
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
            colds.push(cold["us"].as_u64().unwrap());
            warms.push(warm["us"].as_u64().unwrap());
        }
        assert_eq!(colds.len(), ROUNDS);
        let (cold, warm) = (median(colds.clone()), median(warms.clone()));
        eprintln!(
            "load: {id}: cold {colds:?} (median {cold} µs), warm {warms:?} (median {warm} µs)"
        );
        let &(_, cold_gate, warm_gate) = LOAD_GATES.iter().find(|(g, ..)| *g == id).unwrap();
        assert!(
            cold <= cold_gate,
            "{id}: a cold load's median {cold} µs over {cold_gate}"
        );
        assert!(
            warm <= warm_gate,
            "{id}: a warm load's median {warm} µs over {warm_gate}"
        );
    }
    eprintln!("page bundle: {page} B");
    assert!(
        page <= PAGE_BUNDLE_GATE,
        "the page's bundle {page} B over {PAGE_BUNDLE_GATE}"
    );
}
