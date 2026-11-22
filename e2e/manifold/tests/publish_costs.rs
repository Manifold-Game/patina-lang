//! Rung 15, stage 7: what publishing takes, for the report, gated nowhere: the time is
//! jco's and Chromium's, not the compiler's. Each example with predicted or client
//! code, three rounds: the build to ship (the compiler), the pinned jco's transpile
//! and the Wasmtime/jco parity gate in Chromium (the engine's packer's two long steps,
//! run as `publish_component` runs them), and the whole `patina publish` through the
//! packer. A release gate (`release-gates.sh`), pinned to the gates' cores, so its
//! times are one machine's, the lease alone; it needs what a publish needs (Node, the
//! pinned jco, Playwright's Chromium).

mod publish_support;
mod support;

use std::time::Instant;

use publish_support::{EXAMPLES, deps_of, publish};
use support::{Session, copy_sources, repo};

const ROUNDS: usize = 3;

fn ms(since: Instant) -> u128 {
    since.elapsed().as_millis()
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn what_publishing_takes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rows = Vec::new();
    for example in EXAMPLES {
        for round in 0..ROUNDS {
            let root = tmp.path().join(format!("{}-{round}", example.id));
            let dir = root.join(example.id);
            copy_sources(example.id, &dir);
            for extra in example.extra {
                let from = repo().join(extra);
                std::fs::copy(&from, dir.join("scripts").join(from.file_name().unwrap())).unwrap();
            }
            // What it builds on: the stand-ins' data and the base packs (ladder-on-base).
            let deps = deps_of(example);
            let mut session = Session::open(&dir, &deps);
            session.driver.ship = true;
            let t = Instant::now();
            let built = session.build().expect("it compiles");
            let build = ms(t);
            let component = session.component();
            let bytes = std::fs::read(&component).unwrap();
            let entry = format!("{}.js", component.file_stem().unwrap().to_string_lossy());

            let bundle = tempfile::tempdir().unwrap();
            let t = Instant::now();
            cargo_mod::publish::transpile_bundle(&component, bundle.path()).unwrap();
            cargo_mod::publish::smoke_check_bundle(bundle.path(), &entry).unwrap();
            let transpile = ms(t);

            let t = Instant::now();
            let receipt = cargo_mod::parity::run_publish_gate(
                &component,
                &dir.join("mod.toml"),
                bundle.path(),
                &entry,
                cargo_mod::publish::sha256_hex(&bytes),
                cargo_mod::publish::jco_pin(),
                false,
                &deps,
            )
            .unwrap();
            let gate = ms(t);
            assert_eq!(receipt.matched_cases, example.cases.3);

            let t = Instant::now();
            publish(&root.join("whole"), example);
            let whole = ms(t);
            rows.push((example.id, round, built.size, build, transpile, gate, whole));
        }
    }
    println!(
        "| Mod | Round | Component (B) | Build | jco transpile | Parity gate | `patina publish` |"
    );
    println!("|---|---|---|---|---|---|---|");
    for (id, round, size, build, transpile, gate, whole) in rows {
        println!(
            "| {id} | {round} | {size} | {build} ms | {transpile} ms | {gate} ms | {whole} ms |"
        );
    }
}
