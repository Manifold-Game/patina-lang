//! Generated programs that move a conserved amount between mods
//! (`patina_fuzz::ledger`) keep the ledger's law on each of the toy host's three
//! runners, the interpreter, wasmi and wasmtime: after every run, what the ledger's
//! cells hold is what was minted less what was burned, and a run that faults changes
//! no cell. The three must also run each program alike, run by run
//! (`docs/fuzzing.md`).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::Duration;

use patina_fuzz::campaign::programs;
use patina_fuzz::ledger::{self, Program};
use patina_fuzz::rng::Rng;
use patina_fuzz::toy::{Mods, NotLoaded};
use patina_toy::run::{Schedule, Stop, Tier};

/// What the ledger's cells hold, all together.
fn total(cells: &BTreeMap<String, i64>) -> i64 {
    cells.values().sum()
}

/// The program run a run at a time on `tier`, the law checked after each; what each
/// run printed and left, as a log the runners must agree on.
fn audited(tier: &mut dyn Tier, schedule: &Schedule, p: &Program) -> Result<String, String> {
    let mut runs: Vec<(i64, String)> = schedule.starts.iter().map(|s| (0, s.clone())).collect();
    for t in 1..=i64::from(p.ticks) {
        runs.extend(schedule.ticks.iter().map(|s| (t, s.clone())));
    }
    if p.grab {
        runs.push((i64::from(p.ticks), p.grab_entry()));
    }
    let mut log = String::new();
    let mut before = tier.ledger();
    for (now, entry) in runs {
        tier.set_now(now);
        let r = tier.run(&entry);
        let _ = writeln!(log, "{entry}:");
        for l in tier.take_lines() {
            let _ = writeln!(log, "  {l}");
        }
        let cells = tier.ledger();
        if let Some((c, v)) = cells.iter().find(|(_, v)| **v < 0) {
            return Err(format!("conservation: after {entry}, {c} holds {v}\n{log}"));
        }
        match r {
            Ok(_) => {
                let mut made = 0;
                for (k, _) in p.mods.iter().enumerate() {
                    let entry = Program::audit(k);
                    made += tier.run(&entry).map_err(|e| format!("{entry}: {e:?}"))?;
                }
                if total(&cells) != made {
                    return Err(format!(
                        "conservation: after {entry}, the cells hold {} and {made} was minted less burned: {cells:?}\n{log}",
                        total(&cells)
                    ));
                }
            }
            Err(Stop::Fault) => {
                if cells != before {
                    return Err(format!(
                        "conservation: {entry} faulted and the ledger changed: {before:?} to {cells:?}\n{log}"
                    ));
                }
                let why = tier.take_fault().unwrap_or_default();
                let _ = writeln!(log, "  ! fault: {why}");
                break;
            }
            Err(Stop::Broken(e)) => return Err(format!("broken: {entry}: {e}")),
        }
        let _ = writeln!(log, "  ledger {cells:?}");
        before = cells;
    }
    Ok(log)
}

fn check(p: &Program) -> Result<(), String> {
    let src = p.source();
    let specs = patina_toy::mods::parse(&src)?;
    let mods = match Mods::load(specs) {
        Ok(m) => m,
        Err(NotLoaded::Broken(e)) => return Err(format!("does not build: {e}")),
        Err(NotLoaded::Refused(e)) => return Err(format!("refused: {e}")),
    };
    let mut seen: Vec<(&str, String)> = Vec::new();
    for (who, mut tier) in mods.tiers()? {
        let log =
            audited(tier.as_mut(), &mods.schedule, p).map_err(|e| format!("{e}\n(on {who})"))?;
        seen.push((who, log));
    }
    let (first, one) = &seen[0];
    for (who, log) in &seen[1..] {
        if log != one {
            return Err(format!(
                "runners: {first} and {who} disagree\n--- {first}\n{one}--- {who}\n{log}"
            ));
        }
    }
    Ok(())
}

#[test]
fn conserved_amounts_are_conserved_on_every_runner() {
    programs(
        "ledger",
        80,
        Duration::from_secs(60),
        ledger::program,
        check,
        Program::smaller,
        Program::source,
    );
}

/// The generator writes programs that build and load, on a handful of seeds.
#[test]
fn the_generator_writes_ledgers_that_load() {
    for i in 0..10 {
        let p = ledger::program(&mut Rng::case(13, i));
        let src = p.source();
        let specs = patina_toy::mods::parse(&src).expect("the program's mods");
        if let Err(e) = Mods::load(specs) {
            panic!("case {i} does not load: {e:?}\n{src}");
        }
    }
}
