//! Fuzzing and differential testing of Patina's compiler (verification plan, item 4;
//! how to run it: `docs/fuzzing.md`).
//!
//! Three properties, in this crate's test files:
//!
//! - **Never crash** (`tests/never_crash.rs`): the lexer, the parser, the formatter,
//!   the checker and lowering, a whole build against a host's backend (the toy's and
//!   the net host's), and the language server's requests never panic, hang or overflow
//!   the stack, on any text. Inputs are random bytes, token soup from the corpus's own
//!   words, and mutations of the real corpus. Interface text (`patina interface check`
//!   and a dependent's reader) and host profiles changed under `surface` and `guest`
//!   load or are refused with an error; `tests/wire.rs` holds `patina-wire`'s decoders
//!   to the same on any bytes, and to reading back what they write.
//! - **Differential** (`tests/differential.rs`): generated programs that check, run
//!   five ways (the PIR interpreter on the optimised PIR and with the optimiser off,
//!   the wasm the backend makes from each in a separate wasm interpreter, and the
//!   component the toy's generic backend builds, on wasmtime), give the same results,
//!   bit for bit, as an oracle written in Rust that computes them as the language
//!   reference says.
//! - **Several mods** (`tests/several_mods.rs`, `tests/ledger.rs`): generated projects
//!   of mods that call each other, offer a trait, ask `if mod`, raise and hear events,
//!   and fail and undo across mods, run the same on the toy's three runners and as a
//!   model in Rust says; generated moves of a conserved amount keep the ledger's total
//!   at what was minted less what was burned, on every runner, after every run.
//!   Generated programs on the net host's nodes (`tests/net_nodes.rs`), calling and
//!   waiting across nodes, run the same on its three runners.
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
//! - [`toy`]: the toy host's runners: a program's answers from its component, and
//!   projects of several mods on all three runners.
//! - [`state`]: a var read back from a component's kept state.
//! - [`multi`]: projects of several mods, and their model.
//! - [`ledger`]: programs that move a conserved amount.
//! - [`iface`]: the interface corpus and its mutations.
//! - [`profile`]: host profiles, changed.
//! - [`net`]: programs on the net host's many nodes, on its three runners.

pub mod campaign;
/// The toy host's third runner: a mod's components on wasmtime. The toy's own tests'
/// support file, shared rather than copied, so the fuzzer runs a component exactly
/// as the toy's conformance does.
#[allow(dead_code)]
#[path = "../../patina-toy/tests/support/component.rs"]
pub mod component;
pub mod corpus;
pub mod exec;
pub mod iface;
pub mod ledger;
pub mod lsp;
pub mod multi;
pub mod mutate;
pub mod net;
/// The net host's third runner: its component on wasmtime, over many nodes. The net
/// host's own tests' support file, shared as the toy's is.
#[allow(dead_code)]
#[path = "../../patina-net/tests/support/component.rs"]
pub mod net_component;
pub mod profile;
pub mod programs;
pub mod rng;
pub mod runner;
pub mod stages;
pub mod state;
pub mod toy;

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
