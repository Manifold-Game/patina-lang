//! No stage of the compiler panics, hangs or overflows its stack, on any text
//! (`docs/fuzzing.md`), on the toy host. Each test runs a bounded number of seeded
//! cases (`PATINA_FUZZ_CASES` for more, `PATINA_FUZZ_SEED` for others); a failure is
//! minimised and printed, ready to become a regression test.

use std::time::Duration;

use patina_fuzz::campaign::{fnv, fuzz};
use patina_fuzz::{corpus, stages};

#[test]
fn the_lexer_and_parsers_never_crash() {
    fuzz(
        "parse",
        4000,
        Duration::from_secs(20),
        corpus::core(),
        |t| {
            stages::lex(t)?;
            stages::parse(t)
        },
    );
}

#[test]
fn the_formatter_never_crashes() {
    fuzz(
        "format",
        2500,
        Duration::from_secs(20),
        corpus::core(),
        stages::format,
    );
}

#[test]
fn the_checker_and_lowering_never_crash() {
    fuzz(
        "check",
        2000,
        Duration::from_secs(30),
        corpus::core(),
        stages::check,
    );
}

#[test]
fn a_whole_build_never_crashes() {
    let (backend, assets) = stages::backend();
    fuzz(
        "build",
        400,
        Duration::from_secs(60),
        corpus::core(),
        move |t| stages::build(&backend, &assets, &[("a.pta".to_string(), t.to_string())]),
    );
}

#[test]
fn the_language_server_never_crashes() {
    let (backend, assets) = stages::backend();
    let words = &corpus::core().words;
    fuzz(
        "lsp",
        150,
        Duration::from_secs(90),
        corpus::core(),
        move |t| patina_fuzz::lsp::session(&backend, &assets, t, &[], words, fnv(t)),
    );
}
