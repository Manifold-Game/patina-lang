//! What compiling a mod's code costs at load and at each reload (criterion 4: the two
//! compile tiers). For the examples, built as `patina watch` builds them (with their
//! names): the component, then the engine's own rewrites of it before it compiles
//! (`manifold_wasm_host`'s `precompile` path: the fuel meter, the NaN rewrite, the
//! exposed guest state), then Wasmtime's compile of the result with Cranelift, on a
//! configuration that copies the game-module sandbox's (`manifold-wasm-host`'s
//! `base_config`: the same proposals, no relaxed SIMD, epoch interruption, parallel
//! compilation) without its compile cache, so every compile is a real one.
//!
//! The bytes the engine compiles are written to `target/compile-tiers/<mod>.wasm` for
//! `bench/compile-tiers` (Wasmtime 44.0.1, the newest Winch this machine holds
//! offline), which compiles them with Cranelift and with Winch.
//!
//! Prints one JSON line a mod (`{"tier": "cranelift-48", ...}`); measures, gates
//! nothing. At release, pinned (`taskset -c 0-3`), the machine to itself.

mod questbook_rig;
mod support;

use std::path::PathBuf;
use std::time::Instant;

use support::{Session, copy_sources, repo};

/// Compiles of each mod; the median is reported.
const RUNS: usize = 7;

/// The game-module sandbox's configuration, as `manifold-wasm-host`'s `base_config`
/// and `sandboxed` build it, without the compile cache.
fn sandbox_config() -> wasmtime::Config {
    use wasmtime::WasmFeatures as F;
    let mut config = wasmtime::Config::new();
    config.wasm_component_model(true);
    for (feature, on) in [
        (F::MUTABLE_GLOBAL, true),
        (F::SATURATING_FLOAT_TO_INT, true),
        (F::SIGN_EXTENSION, true),
        (F::MULTI_VALUE, true),
        (F::BULK_MEMORY, true),
        (F::REFERENCE_TYPES, true),
        (F::SIMD, true),
        (F::MULTI_MEMORY, true),
        (F::TAIL_CALL, true),
        (F::EXTENDED_CONST, true),
        (F::MEMORY64, true),
        (F::GC, false),
        (F::FUNCTION_REFERENCES, false),
        (F::EXCEPTIONS, false),
        (F::LEGACY_EXCEPTIONS, false),
        (F::THREADS, false),
        (F::SHARED_EVERYTHING_THREADS, false),
        (F::WIDE_ARITHMETIC, false),
        (F::CUSTOM_PAGE_SIZES, false),
        (F::MEMORY_CONTROL, false),
        (F::STACK_SWITCHING, false),
        (F::RELAXED_SIMD, false),
    ] {
        config.wasm_features(feature, on);
    }
    config.epoch_interruption(true);
    config.strategy(wasmtime::Strategy::Cranelift);
    config
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

/// The examples, built: each mod's name and its component file.
fn examples(root: &std::path::Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    // The questbook (the largest example), from its rig, with the mods it uses.
    let dirs = questbook_rig::write_all(&root.join("quests"), questbook_rig::Setup::default());
    questbook_rig::build_all(&dirs);
    let quests = Session::open(&dirs.quests, &dirs.quests_with());
    out.push(("questbook".to_string(), quests.component()));
    // The grapple with its rope, as the browser tests build it.
    let grapple = root.join("patina-grapple");
    copy_sources("patina-grapple", &grapple);
    std::fs::copy(
        repo().join("examples/scripts/08-grapple/grapple_rope.pta"),
        grapple.join("scripts/grapple_rope.pta"),
    )
    .unwrap();
    // The rest as their own tests build them.
    // On base-logic's Cooldown and base-player's Pull (ladder-on-base).
    let mut built = vec![(
        "grapple".to_string(),
        grapple,
        support::standins_and_base(&["base-logic", "base-player"]),
    )];
    for (name, id, with) in [
        // On base-logic: the nova's Cooldown, the trait (ladder-on-base).
        (
            "nova",
            "patina-nova",
            support::standins_and_base(&["base-logic"]),
        ),
        (
            "beltworks",
            "patina-beltworks",
            support::standins_and_base(&["base-logic"]),
        ),
        ("crops", "patina-crops", vec![]),
        // On base-teams' Scoreboard and Sides and base-logic's Zone (ladder-on-base 2).
        (
            "koth",
            "patina-koth",
            support::base_packs(&["base-teams", "base-logic"]),
        ),
        (
            "coin",
            "patina-coin",
            vec![repo().join("tests/mods/test-patina")],
        ),
    ] {
        let dir = root.join(id);
        copy_sources(id, &dir);
        built.push((name.to_string(), dir, with));
    }
    for (name, dir, with) in built {
        let mut s = Session::open(&dir, &with);
        match s.build() {
            Ok(_) => out.push((name, s.component())),
            Err(e) => eprintln!("compile tiers: {name} does not build alone, left out: {e:?}"),
        }
    }
    out
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn what_compiling_each_example_costs() {
    let profile = if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    };
    let tmp = tempfile::tempdir().unwrap();
    let out = repo().join("target/compile-tiers");
    std::fs::create_dir_all(&out).unwrap();
    let engine = wasmtime::Engine::new(&sandbox_config()).unwrap();
    for (name, component) in examples(tmp.path()) {
        let bytes = std::fs::read(&component).unwrap();
        // The engine's rewrites: the meter and the NaN rewrite uncached (the engine
        // caches both by content); the exposed state from its cache after the first.
        let mut rewrite = Vec::new();
        let mut code = Vec::new();
        for _ in 0..RUNS {
            let t = Instant::now();
            let metered = manifold_wasm_meter::instrument_component(&bytes).unwrap();
            let canonical = manifold_wasm_meter::canonicalize_component_nans(&metered).unwrap();
            let exposed = manifold_wasm_host::guest_state::exposed_component(&canonical);
            rewrite.push(t.elapsed().as_secs_f64() * 1e3);
            code = exposed.as_deref().unwrap_or(canonical.as_slice()).to_vec();
        }
        std::fs::write(out.join(format!("{name}.wasm")), &code).unwrap();
        let mut compile = Vec::new();
        for _ in 0..RUNS {
            let t = Instant::now();
            let c = wasmtime::component::Component::from_binary(&engine, &code)
                .unwrap_or_else(|e| panic!("{name} compiles: {e:#}"));
            compile.push(t.elapsed().as_secs_f64() * 1e3);
            drop(c);
        }
        println!(
            "{{\"tier\": \"cranelift-48\", \"profile\": \"{profile}\", \"mod\": \"{name}\", \
             \"component_bytes\": {}, \"compiled_bytes\": {}, \"rewrite_ms\": {:.3}, \
             \"compile_ms\": {:.3}, \"compile_ms_runs\": {:?}}}",
            bytes.len(),
            code.len(),
            median(rewrite),
            median(compile.clone()),
            compile
                .iter()
                .map(|x| (x * 1000.0).round() / 1000.0)
                .collect::<Vec<_>>(),
        );
    }
}
