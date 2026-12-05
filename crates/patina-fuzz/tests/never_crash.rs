//! No stage of the compiler panics, hangs or overflows its stack, on any text
//! (`docs/fuzzing.md`). Each test runs a bounded number of seeded cases
//! (`PATINA_FUZZ_CASES` for more, `PATINA_FUZZ_SEED` for others); a failure is
//! minimised and printed, ready to become a regression test.

use std::time::Duration;

use patina_fuzz::rng::Rng;
use patina_fuzz::runner::{Failure, Worker, minimise};
use patina_fuzz::{base_seed, cases, corpus, long_run, mutate, stages};

/// The text of case `n`: mostly a mutation of a real file, else the file itself,
/// random text or token soup.
fn input(seed: u64, n: u64) -> String {
    let mut r = Rng::case(seed, n);
    let all = corpus::all();
    let vocab = corpus::vocabulary();
    match r.below(10) {
        0 => mutate::random_text(&mut r),
        1 => mutate::soup(&mut r, vocab),
        2 => all[r.index(all.len())].text.clone(),
        _ => {
            let a = &all[r.index(all.len())];
            let b = &all[r.index(all.len())];
            mutate::mutate(&mut r, &a.text, vocab, &b.text)
        }
    }
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Run `stage` over `default` cases (or `PATINA_FUZZ_CASES`); fail with every
/// distinct failure, minimised.
fn fuzz(
    name: &str,
    default: u64,
    deadline: Duration,
    stage: impl Fn(&str) -> Result<(), String> + Send + Sync + Clone + 'static,
) {
    let mut w = Worker::new(name, deadline);
    let seed = base_seed() ^ fnv(name);
    let n = cases(default);
    let started = std::time::Instant::now();
    let mut found: Vec<(String, u64, Failure, String)> = Vec::new();
    for i in 0..n {
        let text = input(seed, i);
        let (t, st) = (text.clone(), stage.clone());
        if let Some(f) = w.run(&text, move || st(&t)) {
            let sig = f.signature();
            if found.iter().any(|(s, ..)| *s == sig) {
                continue;
            }
            eprintln!("{name}: case {i} {f}; minimising");
            let budget = if f == Failure::Hang { 40 } else { 3000 };
            let small = minimise(&text, budget, |cand| {
                let (c, st) = (cand.to_string(), stage.clone());
                w.run_quiet(move || st(&c))
                    .is_some_and(|g| g.signature() == sig)
            });
            found.push((sig, i, f, small));
            if found.len() >= 12 {
                break;
            }
        }
        if long_run() && i % 1000 == 999 {
            eprintln!(
                "{name}: {} cases, {} failures, {:.0?}",
                i + 1,
                found.len(),
                started.elapsed()
            );
        }
    }
    eprintln!(
        "{name}: {n} cases from seed {:#x} in {:.1?}",
        base_seed(),
        started.elapsed()
    );
    if found.is_empty() {
        return;
    }
    let mut report = format!("{name}: {} distinct failures\n", found.len());
    for (_, i, f, small) in &found {
        report += &format!(
            "\n--- case {i}: {f}\nminimised input ({} bytes): {small:?}\n",
            small.len()
        );
    }
    panic!("{report}");
}

#[test]
fn the_lexer_and_parsers_never_crash() {
    fuzz("parse", 4000, Duration::from_secs(20), |t| {
        stages::lex(t)?;
        stages::parse(t)
    });
}

#[test]
fn the_formatter_never_crashes() {
    fuzz("format", 2500, Duration::from_secs(20), stages::format);
}

#[test]
fn the_checker_and_lowering_never_crash() {
    fuzz("check", 2000, Duration::from_secs(30), stages::check);
}

#[test]
fn a_whole_build_never_crashes() {
    let Some((backend, assets)) = stages::backend() else {
        return;
    };
    fuzz("build", 400, Duration::from_secs(60), move |t| {
        stages::build(&backend, &assets, &[("a.pta".to_string(), t.to_string())])
    });
}

#[test]
fn the_language_server_never_crashes() {
    let Some((backend, assets)) = stages::backend() else {
        return;
    };
    fuzz("lsp", 150, Duration::from_secs(90), move |t| {
        patina_fuzz::lsp::session(&backend, &assets, t, &[], fnv(t))
    });
}
