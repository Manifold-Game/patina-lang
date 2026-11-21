//! The two compile tiers (criterion 4), on Wasmtime 44.0.1:
//!
//! 1. **Compile time**: each `<mod>.wasm` in the folder given (the bytes the engine
//!    compiles for that example: `e2e/manifold/tests/compile_tiers.rs` writes them),
//!    compiled as a component with Cranelift and with Winch, on the game-module
//!    sandbox's configuration (the same proposals, no relaxed SIMD, epoch
//!    interruption, parallel compilation, no cache). Winch 44 has no tail calls
//!    (Wasmtime refuses the sandbox's proposals with it), so its configuration is the
//!    sandbox's without them; no Patina component uses one. The median of `RUNS`
//!    compiles.
//! 2. **Run time**: the speed bench's kernels as a bare module (`bench/kernels-wasm`,
//!    built for wasm32 at release), compiled with each and run: how much slower the
//!    editing tier's code is. The median of `RUNS` runs, each answer checked
//!    against the first tier's.
//!
//!   compile-tiers <folder of .wasm components> [<kernels .wasm module>]
//!
//! Prints one JSON line a measure. Pinned (`taskset -c 0-3`), the machine to itself.

use std::path::Path;
use std::time::Instant;

use wasmtime::{Config, Engine, Strategy, WasmFeatures as F};

const RUNS: usize = 7;

fn config(strategy: Strategy, without: &[F]) -> Config {
    let mut config = Config::new();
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
        config.wasm_features(feature, on && !without.contains(&feature));
    }
    config.epoch_interruption(true);
    config.strategy(strategy);
    config
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

/// The proposals Winch 44 refuses that the sandbox turns on.
const WINCH_LACKS: [F; 1] = [F::TAIL_CALL];

fn tiers() -> [(&'static str, Engine); 2] {
    [
        (
            "cranelift-44",
            Engine::new(&config(Strategy::Cranelift, &[])).unwrap(),
        ),
        (
            "winch-44",
            Engine::new(&config(Strategy::Winch, &WINCH_LACKS)).unwrap(),
        ),
    ]
}

fn compile_times(folder: &Path) {
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap_or_else(|e| panic!("{}: {e}", folder.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "wasm"))
        .collect();
    files.sort();
    for (tier, engine) in tiers() {
        for file in &files {
            let name = file.file_stem().unwrap().to_string_lossy();
            let bytes = std::fs::read(file).unwrap();
            let mut times = Vec::new();
            let mut artifact = 0;
            let mut refused = None;
            for _ in 0..RUNS {
                let t = Instant::now();
                match wasmtime::component::Component::from_binary(&engine, &bytes) {
                    Ok(c) => {
                        times.push(t.elapsed().as_secs_f64() * 1e3);
                        artifact = c.serialize().map(|s| s.len()).unwrap_or(0);
                    }
                    Err(e) => {
                        refused = Some(format!("{e:#}"));
                        break;
                    }
                }
            }
            match refused {
                Some(why) => println!(
                    "{{\"tier\": \"{tier}\", \"mod\": \"{name}\", \"refused\": {:?}}}",
                    why
                ),
                None => println!(
                    "{{\"tier\": \"{tier}\", \"mod\": \"{name}\", \"compiled_bytes\": {}, \
                     \"compile_ms\": {:.3}, \"compile_ms_runs\": {:?}, \"artifact_bytes\": {artifact}}}",
                    bytes.len(),
                    median(times.clone()),
                    times
                        .iter()
                        .map(|x| (x * 1000.0).round() / 1000.0)
                        .collect::<Vec<_>>(),
                ),
            }
        }
    }
}

/// The speed bench's sizes (`bench/kernels`).
const KERNELS: [(&str, i64, i64); 5] = [
    ("ints", 100_000, 0),
    ("floats", 400, 100),
    ("structs", 300_000, 0),
    ("maps", 100_000, 256),
    ("strings", 100_000, 0),
];

fn run_times(module: &Path) {
    let bytes = std::fs::read(module).unwrap_or_else(|e| panic!("{}: {e}", module.display()));
    let mut answers: Vec<i64> = Vec::new();
    for (tier, engine) in tiers() {
        let t = Instant::now();
        let m = wasmtime::Module::new(&engine, &bytes).unwrap();
        let compile_ms = t.elapsed().as_secs_f64() * 1e3;
        let mut store = wasmtime::Store::new(&engine, ());
        // Nothing advances the epoch here: a deadline one tick away is never reached.
        store.set_epoch_deadline(1);
        let linker = wasmtime::Linker::new(&engine);
        let instance = linker.instantiate(&mut store, &m).unwrap();
        for (i, (kernel, a, b)) in KERNELS.iter().enumerate() {
            let f = instance
                .get_typed_func::<(i64, i64), i64>(&mut store, kernel)
                .unwrap();
            let mut times = Vec::new();
            let mut answer = 0;
            // Three runs to warm, then the measured ones.
            for run in 0..(3 + RUNS) {
                let t = Instant::now();
                answer = f.call(&mut store, (*a, *b)).unwrap();
                if run >= 3 {
                    times.push(t.elapsed().as_secs_f64() * 1e3);
                }
            }
            if answers.len() == i {
                answers.push(answer);
            }
            assert_eq!(answer, answers[i], "{kernel}: {tier} gives another answer");
            println!(
                "{{\"tier\": \"{tier}\", \"kernel\": \"{kernel}\", \"answer\": {answer}, \
                 \"run_ms\": {:.3}, \"module_compile_ms\": {compile_ms:.3}}}",
                median(times)
            );
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(folder) = args.first() else {
        eprintln!("usage: compile-tiers <folder of .wasm components> [<kernels .wasm module>]");
        std::process::exit(2);
    };
    compile_times(Path::new(folder));
    if let Some(module) = args.get(1) {
        run_times(Path::new(module));
    }
}
