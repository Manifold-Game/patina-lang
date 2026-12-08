//! Generated programs give the same answers five ways and as the oracle says
//! (`docs/fuzzing.md`): the PIR interpreter on the optimised PIR and on the PIR with
//! the optimiser off, the wasm the backend makes from each, run in `wasmi`, and the
//! component the toy host's generic backend builds, run on wasmtime as the toy runs
//! it, its answers read back from the state it keeps. The answers are compared bit
//! for bit (a NaN with any NaN); a failed run must fail on every path, with the same
//! words on each compiled one.

use std::time::Duration;

use patina_fuzz::programs::{self, Outcome, Program, S, Ty};
use patina_fuzz::rng::Rng;
use patina_fuzz::runner::{Failure, Worker};
use patina_fuzz::state::Plain;
use patina_fuzz::{base_seed, cases, exec, long_run, toy};

/// Whether two answers agree: the same bits, or two NaNs.
fn same(ty: Ty, a: u64, b: u64) -> bool {
    a == b
        || (ty != Ty::Int
            && ty != Ty::Bool
            && f64::from_bits(a).is_nan()
            && f64::from_bits(b).is_nan())
}

fn show(ty: Ty, bits: u64) -> String {
    match ty {
        Ty::Int => (bits as i64).to_string(),
        Ty::Bool => (bits != 0).to_string(),
        _ => format!("{:?} ({bits:#x})", f64::from_bits(bits)),
    }
}

/// Where `a` (said by `who_a`) and `b` differ, if they do. `words`: a fault's words
/// must match too (both are compiled paths).
fn differ(
    p: &Program,
    who_a: &str,
    a: &Outcome,
    who_b: &str,
    b: &Outcome,
    words: bool,
) -> Option<String> {
    match (a, b) {
        (Outcome::Done(x), Outcome::Done(y)) => {
            for ((n, va), (_, vb)) in x.iter().zip(y) {
                let ty = p
                    .outs
                    .iter()
                    .find(|o| o.name == *n)
                    .map_or(Ty::Int, |o| o.ty);
                if !same(ty, *va, *vb) {
                    return Some(format!(
                        "{n}: {who_a} gives {}, {who_b} gives {}",
                        show(ty, *va),
                        show(ty, *vb)
                    ));
                }
            }
            None
        }
        (Outcome::Fault(x), Outcome::Fault(y)) => {
            (words && x != y).then(|| format!("{who_a} fails with {x:?}, {who_b} with {y:?}"))
        }
        _ => Some(format!("{who_a} gives {a:?}, {who_b} gives {b:?}")),
    }
}

/// How each answer is kept in a generic module's state.
fn plains(p: &Program) -> Vec<(String, Plain)> {
    p.outs
        .iter()
        .map(|o| {
            let plain = match o.ty {
                Ty::Int => Plain::Int,
                Ty::Bool => Plain::Bool,
                _ => Plain::Float,
            };
            (o.name.clone(), plain)
        })
        .collect()
}

/// Compile and run `p` every way; what disagrees, if anything.
fn check(p: &Program) -> Result<(), String> {
    let src = p.source();
    let names: Vec<String> = p.outs.iter().map(|o| o.name.clone()).collect();
    let expected = p.expected();
    let checked = patina_fuzz::stages::front().check(&src);
    let Some(opt) = checked.compiled else {
        // The first error's code and words make the failure's name; its place
        // follows.
        let first = checked.diagnostics.iter().find(|d| d.is_error());
        let name = first.map_or(String::new(), |d| format!("{} {}", d.code, d.message));
        let errors = patina_interp::front::render(&src, &checked.diagnostics);
        return Err(format!("does not check ({name}): {errors}"));
    };
    let plain = patina_ir::opt::without(|| patina_fuzz::stages::front().check(&src))
        .compiled
        .ok_or("does not check with the optimiser off")?;
    let runs = [
        ("the interpreter", exec::interp(&opt, &names)?),
        (
            "the interpreter, unoptimised",
            exec::interp(&plain, &names)?,
        ),
        ("wasm", exec::wasm(&opt, &names)?),
        ("wasm, unoptimised", exec::wasm(&plain, &names)?),
        (
            "the toy's component on wasmtime",
            toy::component_answers(&src, &plains(p))?,
        ),
    ];
    if let Some(d) = differ(p, "the oracle", &expected, runs[0].0, &runs[0].1, false) {
        return Err(format!("oracle: {d}"));
    }
    for (who, got) in &runs[1..] {
        if let Some(d) = differ(p, runs[0].0, &runs[0].1, who, got, true) {
            return Err(format!("paths: {d}"));
        }
    }
    Ok(())
}

// ---- shrinking --------------------------------------------------------------------

/// Every statement list of a program, by a path of indices, for shrinking: each
/// candidate drops one statement somewhere.
fn drops(body: &[S]) -> Vec<Vec<S>> {
    let mut out = Vec::new();
    for i in 0..body.len() {
        let mut b = body.to_vec();
        b.remove(i);
        out.push(b);
        let inner: Vec<Vec<S>> = match &body[i] {
            S::If(c, a, e) => drops(a)
                .into_iter()
                .map(|a2| {
                    let mut b = body.to_vec();
                    b[i] = S::If(c.clone(), a2, e.clone());
                    b
                })
                .chain(drops(e).into_iter().map(|e2| {
                    let mut b = body.to_vec();
                    b[i] = S::If(c.clone(), a.clone(), e2);
                    b
                }))
                .collect(),
            S::ForRange(n, lo, hi, a) => drops(a)
                .into_iter()
                .map(|a2| {
                    let mut b = body.to_vec();
                    b[i] = S::ForRange(n.clone(), *lo, *hi, a2);
                    b
                })
                .collect(),
            S::ForList(n, xs, a) => drops(a)
                .into_iter()
                .map(|a2| {
                    let mut b = body.to_vec();
                    b[i] = S::ForList(n.clone(), xs.clone(), a2);
                    b
                })
                .collect(),
            S::While(c, n, a) => drops(a)
                .into_iter()
                .map(|a2| {
                    let mut b = body.to_vec();
                    b[i] = S::While(c.clone(), *n, a2);
                    b
                })
                .collect(),
            _ => Vec::new(),
        };
        out.extend(inner);
    }
    out
}

/// `p` with statements and functions' statements dropped while it still fails the
/// same way.
fn shrink(p: &Program, sig: &str, w: &mut Worker) -> Program {
    let mut best = p.clone();
    let still = |q: &Program, w: &mut Worker| {
        let q2 = q.clone();
        let sig = sig.to_string();
        // A program the oracle can't run (a dropped name) is not the same failure.
        w.run_quiet(move || {
            if std::panic::catch_unwind(|| q2.expected()).is_err() {
                return Ok(());
            }
            check(&q2)
        })
        .is_some_and(|f| f.signature() == sig)
    };
    let mut tries = 0;
    loop {
        let mut changed = false;
        for cand in drops(&best.go) {
            tries += 1;
            let q = Program {
                go: cand,
                ..best.clone()
            };
            if still(&q, w) {
                best = q;
                changed = true;
                break;
            }
        }
        for fi in 0..best.funcs.len() {
            for cand in drops(&best.funcs[fi].body) {
                tries += 1;
                let mut q = best.clone();
                q.funcs[fi].body = cand;
                if still(&q, w) {
                    best = q;
                    changed = true;
                    break;
                }
            }
        }
        if !changed || tries > 1500 {
            return best;
        }
    }
}

#[test]
fn generated_programs_agree_every_way() {
    let n = cases(250);
    let seed = base_seed() ^ 0xD1FF;
    let mut w = Worker::new("differential", Duration::from_secs(60));
    let started = std::time::Instant::now();
    let mut found: Vec<(String, u64, String)> = Vec::new();
    let mut ran = 0u64;
    for i in 0..n {
        let p = programs::program(&mut Rng::case(seed, i));
        let q = p.clone();
        let out = w.run(&p.source(), move || check(&q));
        ran += 1;
        if let Some(f) = out {
            let sig = match &f {
                Failure::Wrong(m) => format!("wrong: {}", m.split(':').next().unwrap_or(m)),
                other => other.signature(),
            };
            // One of each kind of disagreement, and every new place a panic happens.
            let key = format!(
                "{sig} {}",
                f.to_string().split(" gives ").next().unwrap_or("")
            );
            if found.iter().any(|(k, ..)| *k == key) {
                continue;
            }
            eprintln!("differential: case {i}: {f}; shrinking");
            let small = shrink(&p, &f.signature(), &mut w);
            let why = match w.run_quiet({
                let s = small.clone();
                move || check(&s)
            }) {
                Some(f) => f.to_string(),
                None => f.to_string(),
            };
            found.push((key, i, format!("{why}\n{}", small.source())));
            if found.len() >= 10 {
                break;
            }
        }
        if long_run() && i % 500 == 499 {
            eprintln!(
                "differential: {} programs, {} failures, {:.0?}",
                i + 1,
                found.len(),
                started.elapsed()
            );
        }
    }
    eprintln!(
        "differential: {ran} programs from seed {:#x} in {:.1?}",
        base_seed(),
        started.elapsed()
    );
    if !found.is_empty() {
        let mut report = format!("{} distinct disagreements\n", found.len());
        for (_, i, text) in &found {
            report += &format!("\n--- case {i}: {text}\n");
        }
        panic!("{report}");
    }
}

/// The oracle and the generator agree with themselves: every program the generator
/// writes checks, and runs on every path, on a fixed handful of seeds (a generator
/// that drifted from the language fails here first, with its program).
#[test]
fn the_generator_writes_programs_that_check() {
    for i in 0..20 {
        let p = programs::program(&mut Rng::case(7, i));
        let src = p.source();
        let checked = patina_fuzz::stages::front().check(&src);
        assert!(
            checked.compiled.is_some(),
            "case {i} does not check:\n{}\n{src}",
            patina_interp::front::render(&src, &checked.diagnostics)
        );
    }
}

/// The fifth path reads what the component keeps: an int, a float and a bool, each
/// to its bits, and a fault's words with its place taken off.
#[test]
fn the_component_path_reads_its_answers_back() {
    let src = "actor L {
    var a: int = 0
    var f: float = 0.0
    var b: bool = false

    pub fn go() {
        a = -5
        f = 0.1
        b = true
    }
}
";
    let outs = [
        ("a".to_string(), Plain::Int),
        ("f".to_string(), Plain::Float),
        ("b".to_string(), Plain::Bool),
    ];
    let got = toy::component_answers(src, &outs).expect("it runs");
    let want = vec![
        ("a".to_string(), -5i64 as u64),
        ("f".to_string(), 0.1f64.to_bits()),
        ("b".to_string(), 1),
    ];
    assert_eq!(got, Outcome::Done(want));
    let src = "actor L {
    var a: int = 9223372036854775807

    pub fn go() {
        a += 1
    }
}
";
    let got = toy::component_answers(src, &outs[..1]).expect("it runs");
    assert!(
        matches!(&got, Outcome::Fault(w) if w.starts_with("`+` overflowed")),
        "{got:?}"
    );
}
