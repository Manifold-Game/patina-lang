//! Fuzzing and differential testing of Patina's compiler (verification plan, item 4;
//! how to run it: `docs/fuzzing.md`).
//!
//! Two properties, each a test file of this crate:
//!
//! - **Never crash** (`tests/never_crash.rs`): the lexer, the parser, the formatter,
//!   the checker and lowering, a whole build against a host's backend, and the
//!   language server's requests never panic, hang or overflow the stack, on any text.
//!   Inputs are random bytes, token soup from the corpus's own words, and mutations of
//!   the real corpus (the core's: the toy host's `conformance/core/` and `hosts/toy/`).
//! - **Differential** (`tests/differential.rs`): generated programs that check, run
//!   three ways (the PIR interpreter, the same PIR with the optimiser off, and the
//!   wasm the backend makes in a separate wasm interpreter), give the same results,
//!   bit for bit, as an oracle written in Rust that computes them as the language
//!   reference says.
//!
//! Everything is seeded: a case is its seed and its number, the same on every
//! machine. The default run is bounded to fit about a minute; `PATINA_FUZZ_CASES`
//! sets how many cases each test runs and `PATINA_FUZZ_SEED` where they start. A
//! failure is minimised before it is reported, and its input printed, ready to be a
//! regression test (`tests/regressions.rs`).
//!
//! - [`rng`]: the seeded generator.
//! - [`corpus`]: the real Patina text the mutations start from.
//! - [`campaign`]: seeded cases from a corpus, run by a stage, failures minimised.
//! - [`mutate`]: random bytes, token soup and mutations.
//! - [`runner`]: one case on a thread with the compiler's stack and a deadline; panics
//!   caught even where the code under test swallows them; minimising.
//! - [`stages`]: each stage under test, as a function of the text, on the toy host
//!   (a host fuzzes its own backend with the same stages and [`campaign`]).
//! - [`lsp`]: a language server over an in-memory mod, and its requests.
//! - [`programs`]: well-typed programs and the oracle's answers.
//! - [`exec`]: a compiled program run in the interpreter and in wasm.

pub mod campaign;
pub mod corpus;
pub mod exec;
pub mod lsp;
pub mod mutate;
pub mod programs;
pub mod rng;
pub mod runner;
pub mod stages;

use std::path::PathBuf;

/// The top of this repository.
pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository")
}

/// How many cases a test runs: `PATINA_FUZZ_CASES` when set (a long run), else the
/// test's own bounded default.
pub fn cases(default: u64) -> u64 {
    std::env::var("PATINA_FUZZ_CASES")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

/// Where a run's seeds start: `PATINA_FUZZ_SEED` when set, else a fixed one, so the
/// default run is the same every time.
pub fn base_seed() -> u64 {
    std::env::var("PATINA_FUZZ_SEED")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0x05EE_D0F7_A71A)
}

/// Whether this is a long run (`PATINA_FUZZ_CASES` set): progress is printed.
pub fn long_run() -> bool {
    std::env::var_os("PATINA_FUZZ_CASES").is_some()
}
