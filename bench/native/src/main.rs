//! The native row of the speed benchmark: each kernel run `WARM` times, then timed
//! `RUNS` times in-process; one JSON line per kernel on stdout.
//!
//!     patina-bench-native [kernel...]

use std::time::Instant;

use patina_bench_kernels::{DIAGNOSTICS, KERNELS};

/// The default warm-up and measured runs; `BENCH_WARM` and `BENCH_RUNS` change
/// them, for a quick check of the answers.
const WARM: usize = 3;
const RUNS: usize = 9;

fn count(var: &str, default: usize) -> usize {
    std::env::var(var)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn main() {
    let only: Vec<String> = std::env::args().skip(1).collect();
    let (warm, measured) = (count("BENCH_WARM", WARM), count("BENCH_RUNS", RUNS));
    for (name, kernel) in KERNELS.into_iter().chain(DIAGNOSTICS) {
        if !only.is_empty() && !only.iter().any(|o| o == name) {
            continue;
        }
        // The first warm-up run gives the answer the measured runs must repeat.
        let result = kernel();
        for _ in 1..warm {
            std::hint::black_box(kernel());
        }
        let mut runs = Vec::with_capacity(measured);
        for _ in 0..measured {
            let started = Instant::now();
            let got = std::hint::black_box(kernel());
            runs.push(started.elapsed().as_secs_f64() * 1e6);
            assert_eq!(got, result, "{name} gave two answers");
        }
        let runs: Vec<String> = runs.iter().map(|us| format!("{us:.1}")).collect();
        println!(
            "{{\"lang\": \"native\", \"kernel\": \"{name}\", \"result\": {result}, \"runs_us\": [{}]}}",
            runs.join(", ")
        );
    }
}
