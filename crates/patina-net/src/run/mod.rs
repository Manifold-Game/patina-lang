//! The net runner: what the net host does with a mod, on many nodes.
//!
//! A run follows a [`Plan`]. The plan makes the nodes (handles 1, 2, …) and says
//! which parts each carries; the net host keeps a copy of each part on each node
//! that carries it (`guest.instances`). First every node's parts' `on start` run,
//! node by node, each node's in the order the mod declares its parts. Then the
//! clock beats: at each beat (1, 2, …) `clock.now()` gives the beat, and every
//! node's parts' `on beat` run. After a beat's bodies (and after the starts, at beat
//! 0), each node's paused calls are resumed when the beat has reached the wake that
//! node last gave (`tasks.wake`); the net host has ten beats a second, so `wait 1s`
//! is ten beats. A plan may reload the mod after a beat's work: every node's copies
//! kept as bytes by the host, a fresh instance made, and the copies read back. A plan
//! may take a node away after a beat's work (`gone 2 after 5`): its copies are
//! dropped, nothing of it runs again, and the host sends its gone notice
//! (`guest.instances.gone`), so each paused call waiting on one of its events ends
//! with `none`. Last, the plan's entry runs on its node, and its `int` is the run's
//! answer.
//!
//! A call onto another node's part goes through the host, which runs it in a run of
//! its own about that node ([`patina_link::generic::calls`]); a call back into a
//! node whose run is in progress is refused, and traps its caller. A paused call on
//! one node may wait for a function that waits on another, or for another node's
//! event: the answer crosses between the nodes' runs as the host carries it
//! (`tasks.send`, `deliver`).
//!
//! The run is the same on each tier: [`interp`] (the PIR interpreter over the front
//! end's output, one world for each node) and [`wasm`] (the built component's core
//! module on wasmi, a pool of instances over the host's copies). Each gives a
//! [`Transcript`]: the lines logged, the answer, and where a fault ended the run.

pub mod build;
pub mod interp;
pub mod wasm;

use std::collections::BTreeSet;

use patina_sema::UnitSig;
pub use patina_toy::run::{Stop, Transcript};

/// What a run does: its nodes, how long the clock beats, and what runs last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Each node, by its handle, with the parts it carries by name, in the order
    /// the nodes were made.
    pub nodes: Vec<(u64, Vec<String>)>,
    /// How many beats the clock runs.
    pub beats: u32,
    /// The beats after whose work the mod is reloaded ([`NodeTier::reload`]).
    pub reloads: Vec<u32>,
    /// The nodes taken away, each after a beat's work ([`NodeTier::gone`]): the
    /// beat, then the node.
    pub gone: Vec<(u32, u64)>,
    /// The body run last, on a node: its `int` is the run's answer.
    pub call: Option<(u64, String)>,
}

impl Plan {
    /// The plan a script's header writes: a comment line `// run: node 1 Ringer,
    /// node 2 Bell Lamp, beats 12, reload 3, gone 2 after 5, call 1 Ringer.report`.
    /// `node`, `reload` and `gone` may be given more than once, the nodes in the
    /// order they are made.
    pub fn of_script(text: &str) -> Result<Plan, String> {
        let mut plan = Plan::default();
        let Some(line) = text.lines().find_map(|l| l.trim().strip_prefix("// run:")) else {
            return Err("a net program says its nodes on a `// run:` line".into());
        };
        let count = |what: &str, n: &str| -> Result<u32, String> {
            n.trim()
                .parse()
                .map_err(|_| format!("`// run:` {what} `{n}` is no count"))
        };
        for part in line.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let mut words = part.split_whitespace();
            match (words.next(), words.next()) {
                (Some("node"), Some(h)) => {
                    let h = u64::from(count("node", h)?);
                    if h == 0 || plan.nodes.iter().any(|(n, _)| *n == h) {
                        return Err(format!("`// run:` node {h} is no new handle after 0"));
                    }
                    plan.nodes.push((h, words.map(str::to_string).collect()));
                }
                (Some("beats"), Some(n)) => plan.beats = count("beats", n)?,
                (Some("reload"), Some(n)) => plan.reloads.push(count("reload", n)?),
                (Some("gone"), Some(h)) => {
                    let node = u64::from(count("gone", h)?);
                    let beat = match (words.next(), words.next()) {
                        (Some("after"), Some(n)) => count("gone", n)?,
                        _ => {
                            return Err(format!(
                                "`// run:` `{part}` says `gone <node> after <beat>`"
                            ));
                        }
                    };
                    plan.gone.push((beat, node));
                }
                (Some("call"), Some(h)) => {
                    let entry = words
                        .next()
                        .ok_or_else(|| format!("`// run:` `{part}` names no body"))?;
                    plan.call = Some((u64::from(count("call", h)?), entry.to_string()));
                }
                _ => return Err(format!("`// run:` doesn't know `{part}`")),
            }
        }
        Ok(plan)
    }

    /// Each node's handle, with the indexes among `units` of the parts it carries.
    pub fn carried(&self, units: &[UnitSig]) -> Result<Vec<(u64, BTreeSet<usize>)>, String> {
        let index = |name: &str| {
            units
                .iter()
                .position(|u| u.name == name)
                .ok_or_else(|| format!("`// run:` names `{name}`, which is no part of the mod"))
        };
        (self.nodes.iter())
            .map(|(h, names)| {
                Ok((
                    *h,
                    names.iter().map(|n| index(n)).collect::<Result<_, _>>()?,
                ))
            })
            .collect()
    }
}

/// When the runner runs each body, from the mod's parts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schedule {
    /// Each part's `on start`, by its handler's qualified name and its part's index,
    /// in the mod's order.
    pub starts: Vec<(usize, String)>,
    /// Each part's `on beat`.
    pub beats: Vec<(usize, String)>,
}

impl Schedule {
    /// The schedule of a mod's parts. Fails on a handler the net host doesn't run
    /// on its own (a timer).
    pub fn of(units: &[UnitSig]) -> Result<Schedule, String> {
        let mut s = Schedule::default();
        for (ci, u) in units.iter().enumerate() {
            for h in &u.handlers {
                match (h.event.as_str(), h.every.as_deref()) {
                    ("start", _) => s.starts.push((ci, h.qualified.clone())),
                    ("beat", _) => s.beats.push((ci, h.qualified.clone())),
                    (_, Some(every)) => {
                        return Err(format!(
                            "`{}`: the net runner runs no timer (`on every {every}`)",
                            h.qualified
                        ));
                    }
                    _ => {}
                }
            }
        }
        Ok(s)
    }
}

/// A tier: something that runs a mod's bodies by name, each on a node. The runner
/// drives it.
pub trait NodeTier {
    /// Set what `clock.now()` gives.
    fn set_now(&mut self, beat: i64);
    /// Run the body named `entry` (a handler's qualified name, or a function's that
    /// takes nothing) on node `node`, then what its run sent handed on: its `int`,
    /// or 0.
    fn run(&mut self, node: u64, entry: &str) -> Result<i64, Stop>;
    /// Resume node `node`'s paused calls due at beat `now`, then what the run sent
    /// handed on (`resume(handle, now)`).
    fn resume(&mut self, node: u64, now: i64) -> Result<(), Stop>;
    /// The beat node `node` last said its paused calls are next due (`tasks.wake`):
    /// -1 when none waits, 0 for the next resume.
    fn wake(&self, node: u64) -> i64;
    /// Every node's copies kept as the host keeps them, a fresh instance made, and
    /// the copies read back there: what a host does across a save of its game.
    fn reload(&mut self) -> Result<(), String>;
    /// Node `node` taken away: its copies, wake and keys dropped, then its gone
    /// notice sent ([`patina_ir::carrier_gone_key`], no values) to each node whose
    /// paused calls listen for it, a run of its own each.
    fn gone(&mut self, node: u64) -> Result<(), Stop>;
    /// The lines logged since the last call, in order.
    fn take_lines(&mut self) -> Vec<String>;
    /// Where and why the last run that faulted did, as the module said it through
    /// `log.fault` (`scripts/main.pta:9: …`), if it said.
    fn take_fault(&mut self) -> Option<String>;
}

/// Drive `tier` through `plan`, running each body when `schedule` says, on the
/// nodes that carry its part.
pub fn drive(
    tier: &mut dyn NodeTier,
    schedule: &Schedule,
    plan: &Plan,
    units: &[UnitSig],
) -> Result<Transcript, String> {
    let mut nodes = plan.carried(units)?;
    let mut t = Transcript::default();
    tier.set_now(0);
    let mut due = &schedule.starts;
    let mut beat = 0;
    loop {
        for (node, carried) in &nodes {
            for (_, entry) in due.iter().filter(|(ci, _)| carried.contains(ci)) {
                let r = tier.run(*node, entry);
                if !keep(tier, &mut t, r.map(|_| ()), || {
                    format!("{entry} on node {node}")
                })? {
                    return Ok(t);
                }
            }
        }
        for (node, _) in &nodes {
            if (0..=i64::from(beat)).contains(&tier.wake(*node)) {
                let r = tier.resume(*node, i64::from(beat));
                let at = || format!("a call resumed on node {node} at beat {beat}");
                if !keep(tier, &mut t, r, at)? {
                    return Ok(t);
                }
            }
        }
        if plan.reloads.contains(&beat) {
            tier.reload()?;
        }
        for (_, node) in plan.gone.iter().filter(|(at, _)| *at == beat) {
            nodes.retain(|(n, _)| n != node);
            t.lines.push(format!("~ node {node} is gone"));
            let r = tier.gone(*node);
            let at = || format!("node {node}'s gone notice at beat {beat}");
            if !keep(tier, &mut t, r, at)? {
                return Ok(t);
            }
        }
        if beat == plan.beats {
            break;
        }
        beat += 1;
        tier.set_now(i64::from(beat));
        due = &schedule.beats;
    }
    if let Some((node, entry)) = &plan.call {
        let r = tier.run(*node, entry);
        let answer = r.as_ref().ok().copied();
        if keep(tier, &mut t, r.map(|_| ()), || {
            format!("{entry} on node {node}")
        })? {
            t.answer = answer;
        }
    }
    Ok(t)
}

/// What one run logged kept: false when it faulted (the transcript says where).
fn keep(
    tier: &mut dyn NodeTier,
    t: &mut Transcript,
    r: Result<(), Stop>,
    at: impl FnOnce() -> String,
) -> Result<bool, String> {
    t.lines.extend(tier.take_lines());
    match r {
        Ok(()) => Ok(true),
        Err(Stop::Fault) => {
            t.fault = Some(match tier.take_fault() {
                Some(why) => format!("{}: {why}", at()),
                None => at(),
            });
            Ok(false)
        }
        Err(Stop::Broken(e)) => Err(e),
    }
}
