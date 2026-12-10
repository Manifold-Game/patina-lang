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

/// A campaign over generated programs: `default` cases (or `PATINA_FUZZ_CASES`), each
/// program made by `make` from its case's generator and run by `check` on a
/// [`Worker`] with `deadline`. A failure is shrunk while it still fails the same
/// way, each candidate one of `smaller`'s, and reported with the program as `show`
/// writes it. A test of generated programs is this and its generator, its check and
/// its shrinking.
pub fn programs<P: Clone + Send + 'static>(
    name: &str,
    default: u64,
    deadline: Duration,
    make: impl Fn(&mut Rng) -> P,
    check: fn(&P) -> Result<(), String>,
    smaller: impl Fn(&P) -> Vec<P>,
    show: impl Fn(&P) -> String,
) {
    let mut w = Worker::new(name, deadline);
    let seed = base_seed() ^ fnv(name);
    let n = cases(default);
    let started = std::time::Instant::now();
    let mut found: Vec<(String, u64, String)> = Vec::new();
    let fails_as = |q: &P, w: &mut Worker| {
        let q = q.clone();
        w.run_quiet(move || check(&q))
    };
    for i in 0..n {
        let p = make(&mut Rng::case(seed, i));
        let Some(f) = ({
            let q = p.clone();
            w.run(&show(&p), move || check(&q))
        }) else {
            if long_run() && i % 200 == 199 {
                eprintln!(
                    "{name}: {} programs, {} failures, {:.0?}",
                    i + 1,
                    found.len(),
                    started.elapsed()
                );
            }
            continue;
        };
        let sig = f.signature();
        if found.iter().any(|(s, ..)| *s == sig) {
            continue;
        }
        eprintln!("{name}: case {i}: {f}; shrinking");
        // A hang costs its deadline a try.
        let budget = if f == Failure::Hang { 6 } else { 400 };
        let mut best = (p, f);
        let mut tries = 0;
        'shrink: while tries < budget {
            for cand in smaller(&best.0) {
                tries += 1;
                if let Some(g) = fails_as(&cand, &mut w).filter(|g| g.signature() == sig) {
                    best = (cand, g);
                    continue 'shrink;
                }
                if tries >= budget {
                    break;
                }
            }
            break;
        }
        found.push((sig, i, format!("{}\n{}", best.1, show(&best.0))));
        if found.len() >= 8 {
            break;
        }
    }
    eprintln!(
        "{name}: {n} programs from seed {:#x} in {:.1?}",
        base_seed(),
        started.elapsed()
    );
    if !found.is_empty() {
        let mut report = format!("{name}: {} distinct failures\n", found.len());
        for (_, i, text) in &found {
            report += &format!("\n--- case {i}: {text}\n");
        }
        panic!("{report}");
    }
}
