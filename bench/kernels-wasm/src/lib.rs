//! `bench/kernels` exported from a bare wasm module, each as `(a, b) -> answer` with
//! its sizes passed in (as a setting is read at run time): a host takes its sandbox's
//! costs apart by running this module on its own wasm engine, plain, metered, and
//! metered with NaNs canonicalised (Manifold's is patina-manifold's e2e speed test).

use patina_bench_kernels as k;

#[unsafe(no_mangle)]
pub extern "C" fn ints(n: i64, _: i64) -> i64 {
    k::ints(n)
}

#[unsafe(no_mangle)]
pub extern "C" fn floats(side: i64, most: i64) -> i64 {
    k::floats(side, most)
}

#[unsafe(no_mangle)]
pub extern "C" fn structs(steps: i64, _: i64) -> i64 {
    k::structs(steps)
}

#[unsafe(no_mangle)]
pub extern "C" fn maps(draws: i64, buckets: i64) -> i64 {
    k::maps(draws, buckets)
}

#[unsafe(no_mangle)]
pub extern "C" fn strings(n: i64, _: i64) -> i64 {
    k::strings(n)
}

#[unsafe(no_mangle)]
pub extern "C" fn ints_checked(n: i64, _: i64) -> i64 {
    k::ints_checked(n)
}
