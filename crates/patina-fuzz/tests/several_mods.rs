//! Generated programs of several mods (`patina_fuzz::multi`: calls between mods,
//! traits offered across them, `if mod`, events between them, and failures that undo
//! across them) give the same transcript on the toy host's three runners, the
//! interpreter, wasmi and wasmtime, and the transcript the model says
//! (`docs/fuzzing.md`).

use std::time::Duration;

use patina_fuzz::campaign::programs;
use patina_fuzz::multi::{self, Program};
use patina_fuzz::rng::Rng;
use patina_fuzz::toy::{Mods, NotLoaded};
use patina_toy::run::{self, Plan};

/// The program on the three runners and in the model; what disagrees, if anything.
fn check(p: &Program) -> Result<(), String> {
    let src = p.source();
    let specs = patina_toy::mods::parse(&src)?;
    let mods = match Mods::load(specs) {
        Ok(m) => m,
        Err(NotLoaded::Broken(e)) => return Err(format!("does not build: {e}")),
        Err(NotLoaded::Refused(e)) => return Err(format!("refused: {e}")),
    };
    let plan = Plan::of_script(&src)?;
    let mut seen: Vec<(&str, String)> = Vec::new();
    for (who, mut tier) in mods.tiers()? {
        let ran = run::drive(tier.as_mut(), &mods.schedule, &plan)?;
        let mut t = ran.render();
        // Every loaded mod's state, after the plan; none after a fault, which ends a
        // plan (a component a trap went through can't be entered again), and which
        // the model never expects: the transcript shows it.
        let read = ran.faults.is_empty();
        for (k, spec) in (mods.specs.iter().enumerate()).filter(|(_, s)| read && !s.unloaded) {
            let got = tier.run(&multi::report(k));
            t += &format!(
                "{} = {}
",
                spec.id,
                got.map_err(|e| format!("{e:?}"))?
            );
        }
        seen.push((who, t));
    }
    let (first, one) = &seen[0];
    for (who, t) in &seen[1..] {
        if t != one {
            return Err(format!(
                "runners: {first} and {who} disagree\n--- {first}\n{one}--- {who}\n{t}"
            ));
        }
    }
    let want = p.expected();
    if *one != want {
        return Err(format!(
            "model: the runners and the model disagree\n--- the runners\n{one}--- the model\n{want}"
        ));
    }
    Ok(())
}

#[test]
fn several_mods_agree_on_every_runner_and_with_the_model() {
    programs(
        "several-mods",
        100,
        Duration::from_secs(60),
        multi::program,
        check,
        Program::smaller,
        Program::source,
    );
}

/// The generator writes programs that build and load, on a handful of seeds (a
/// generator that drifted from the language fails here first, with its program).
#[test]
fn the_generator_writes_mods_that_load() {
    for i in 0..10 {
        let p = multi::program(&mut Rng::case(11, i));
        let src = p.source();
        let specs = patina_toy::mods::parse(&src).expect("the program's mods");
        if let Err(e) = Mods::load(specs) {
            panic!("case {i} does not load: {e:?}\n{src}");
        }
    }
}
