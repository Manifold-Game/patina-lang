//! A fuzzing campaign: seeded cases made from a corpus, each run by a stage on a
//! [`Worker`] with a deadline, every distinct failure minimised and reported. The
//! core's tests run it over the toy host's corpus; a host runs the same over its own
//! (its corpus, [`crate::corpus::Corpus::read`]; its backend, [`crate::stages::build`]).

use std::time::Duration;

use crate::corpus::Corpus;
use crate::rng::Rng;
use crate::runner::{Failure, Worker, minimise};
use crate::{base_seed, cases, long_run, mutate};

/// The text of case `n`: mostly a mutation of a real file, else the file itself,
/// random text or token soup.
pub fn input(corpus: &Corpus, seed: u64, n: u64) -> String {
    let mut r = Rng::case(seed, n);
    let all = &corpus.entries;
    let vocab = &corpus.words;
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

/// A text's FNV-1a hash: a stage's name's seed, a session's from its text.
pub fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Run `stage` over `default` cases (or `PATINA_FUZZ_CASES`) made from `corpus`; fail
/// with every distinct failure, minimised.
pub fn fuzz(
    name: &str,
    default: u64,
    deadline: Duration,
    corpus: &Corpus,
    stage: impl Fn(&str) -> Result<(), String> + Send + Sync + Clone + 'static,
) {
    let mut w = Worker::new(name, deadline);
    let seed = base_seed() ^ fnv(name);
    let n = cases(default);
    let started = std::time::Instant::now();
    let mut found: Vec<(String, u64, Failure, String)> = Vec::new();
    for i in 0..n {
        let text = input(corpus, seed, i);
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
