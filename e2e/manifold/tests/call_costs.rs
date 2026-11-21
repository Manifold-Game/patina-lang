//! The call bench (`bench/browser-calls`), natively: what a call between two Patina
//! mods costs, read from the server's own cost ledger, for the same mods the browser
//! runs in `bench/browser-calls/calls.mjs` (criterion 4: cross-mod calls in the
//! browser).
//!
//! `patina-callee` offers two functions two ways: `add` stores a var, `read` answers.
//! It gives each player who joins a `Tally` with them (a direct call on another
//! entity's component, through the player), and its world's `Ledger` offers them as
//! the trait `Tallying` (a call through a trait, through `world.all`). Each of six
//! caller mods has one world component whose timer, every second, runs a loop of 2,000
//! turns: calling `add` (`patina-calls-store`, `patina-calls-trait-store`), calling
//! `read` (`…-answer`), or calling nothing (`…-none`). A caller mod's timer row is its
//! loop's alone; the callee's fuel and time are its caller's. One call: (the loop with
//! calls − the loop without) / 2,000. Each caller says once in the script log what its
//! loop added up to, so a loop that found nothing to call fails the test.
//!
//! Three readings, a window (600 ticks) apart, each the mean of the runs in the
//! window; the median of the three. Prints one JSON line a reading and a summary;
//! gates nothing. At release, pinned (`taskset -c 0-3`), the machine to itself.

mod support;

use std::path::Path;

use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, player_pack, repo};

const PACK: &str = "patina-e2e-calls";
/// Direct store, answer, none; then the same through the trait.
const CALLERS: [&str; 6] = [
    "patina-calls-store",
    "patina-calls-answer",
    "patina-calls-none",
    "patina-calls-trait-store",
    "patina-calls-trait-answer",
    "patina-calls-trait-none",
];
/// Turns of each loop.
const TURNS: f64 = 2000.0;
/// Readings, a window apart.
const READINGS: usize = 3;

/// Copy `bench/browser-calls/<name>`'s sources (its manifest, scripts and data) to `to`.
fn copy_bench(name: &str, to: &Path) {
    fn walk(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let p = e.path();
            let name = e.file_name();
            if p.is_dir() {
                if name != ".patina" {
                    walk(&p, &to.join(&name));
                }
            } else if p
                .extension()
                .is_some_and(|x| x == "pta" || x == "ron" || x == "toml")
                && name != "contract.toml"
            {
                std::fs::copy(&p, to.join(&name)).unwrap();
            }
        }
    }
    walk(&repo().join("bench/browser-calls").join(name), to);
}

/// A mod's timer row over the ledger's window: runs, fuel, wall µs.
fn timers(server: &mut Server, module: &'static str) -> (u64, u64, u64) {
    server
        .with_world(move |world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                .entries(Some(module))
                .into_iter()
                .filter(|r| r.name.contains("timers"))
                .fold((0, 0, 0), |a, r| {
                    (
                        a.0 + r.stats.calls,
                        a.1 + r.stats.fuel,
                        a.2 + r.stats.wall_us,
                    )
                })
        })
        .unwrap()
}

/// Every row of a mod's ledger: its entry, runs, wall µs.
fn rows(server: &mut Server, module: &'static str) -> Vec<(String, u64, u64)> {
    server
        .with_world(move |world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                .entries(Some(module))
                .into_iter()
                .map(|r| (r.name.to_string(), r.stats.calls, r.stats.wall_us))
                .collect()
        })
        .unwrap()
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn what_a_call_between_mods_costs_natively() {
    let profile = if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    };
    let tmp = tempfile::tempdir().unwrap();
    let callee = tmp.path().join("patina-callee");
    copy_bench("patina-callee", &callee);
    Session::open(&callee, &[])
        .build()
        .unwrap_or_else(|e| panic!("the callee compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[], true);
    let mut boot = ModTest::at(&callee).with_dev_mod(&pack);
    for caller in CALLERS {
        let dir = tmp.path().join(caller);
        copy_bench(caller, &dir);
        Session::open(&dir, std::slice::from_ref(&callee))
            .build()
            .unwrap_or_else(|e| panic!("{caller} compiles: {e:#?}"));
        boot = boot.with_dev_mod(&dir);
    }
    let mut server = boot
        .boot()
        .expect("the mods boot")
        .serve_with(ServeOptions::default().fill_block(format!("{PACK}:floor")))
        .expect("a session");
    let mut ada = server.join("ada").expect("joins");
    let window = server
        .with_world(|w| {
            w.resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                .window()
        })
        .unwrap();
    // A window to settle, then the readings.
    server.step_with(&mut [&mut ada], window).unwrap();
    let mut per_run: Vec<[f64; 6]> = Vec::new();
    let mut fuel: Vec<[f64; 6]> = Vec::new();
    for reading in 0..READINGS {
        server.step_with(&mut [&mut ada], window).unwrap();
        let mut walls = [0.0; 6];
        let mut fuels = [0.0; 6];
        for (i, caller) in CALLERS.into_iter().enumerate() {
            let (runs, f, wall) = timers(&mut server, caller);
            assert!(
                runs >= 5,
                "{caller}'s timer ran {runs} times in the window; its rows: {:?}",
                rows(&mut server, caller)
            );
            walls[i] = wall as f64 / runs as f64;
            fuels[i] = f as f64 / runs as f64;
            println!(
                "{{\"host\": \"native\", \"profile\": \"{profile}\", \"reading\": {reading}, \
                 \"mod\": \"{caller}\", \"runs\": {runs}, \"fuel_per_run\": {:.0}, \
                 \"wall_us_per_run\": {:.1}}}",
                fuels[i], walls[i]
            );
        }
        per_run.push(walls);
        fuel.push(fuels);
    }
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no script problems: {problems:#?}");
    // Each loop ran over what it calls: each caller says what it added up to.
    let told: Vec<(String, String)> = server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptFeedLog>()
                .logs()
                .filter(|l| l.message.starts_with("bench: "))
                .map(|l| (l.module.to_string(), l.message.clone()))
                .collect()
        })
        .unwrap();
    for caller in CALLERS {
        assert!(
            told.iter().any(|(m, said)| m == caller
                && said
                    .strip_prefix("bench: ")
                    .and_then(|sum| sum.chars().next())
                    .is_some_and(|c| ('1'..='9').contains(&c))),
            "{caller}'s loop found nothing to call: {told:?}"
        );
    }
    // One call: (the loop with calls − the loop without (`none`)) / 2,000.
    let call =
        |k: usize, none: usize| median(per_run.iter().map(|w| (w[k] - w[none]) / TURNS).collect());
    let call_fuel =
        |k: usize, none: usize| median(fuel.iter().map(|f| (f[k] - f[none]) / TURNS).collect());
    for (way, base) in [("direct", 0), ("trait", 3)] {
        println!(
            "{{\"host\": \"native\", \"profile\": \"{profile}\", \"summary\": \"{way}\", \
             \"store_us\": {:.3}, \"answer_us\": {:.3}, \"store_fuel\": {:.0}, \
             \"answer_fuel\": {:.0}, \"loop_us_per_run\": {:.1}}}",
            call(base, base + 2),
            call(base + 1, base + 2),
            call_fuel(base, base + 2),
            call_fuel(base + 1, base + 2),
            median(per_run.iter().map(|w| w[base + 2]).collect()),
        );
    }
    server.shutdown().unwrap();
    drop(tmp);
}
