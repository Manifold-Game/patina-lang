//! The net runner: what the net host does with mods, on many nodes.
//!
//! A run follows a [`Plan`]. The plan makes the nodes (handles 1, 2, …) and says
//! which parts each carries; the net host keeps a copy of each part on each node
//! that carries it (`guest.instances`). First every node's parts' `on start` run,
//! node by node, each node's mod by mod in the order they load and each mod's in the
//! order it declares its parts. Then the clock beats: at each beat (1, 2, …)
//! `clock.now()` gives the beat, and every node's parts' `on beat` run, then their
//! timers due at the beat (`on every 1s`, every whole count of beats nearest the
//! interval the core worked out, at least one). After a beat's bodies (and after the
//! starts, at beat 0), each node's paused calls are resumed, mod by mod, when the
//! beat has reached the wake that mod last gave for the node (`tasks.wake`); the net
//! host has ten beats a second, so `wait 1s` is ten beats. A plan may reload the
//! mods after a beat's work: every node's copies kept as bytes by the host, fresh
//! instances made, and the copies read back. It may release the mod's next version
//! after a beat's work (`release 3`): the host takes up the next build over the
//! copies it keeps and calls the module's `upgrade(handle)` for each node in turn, so
//! each copy an older version kept runs its part's `upgrade(old)`; when one faults,
//! the release is refused, every copy put back, and the version running runs on. A
//! plan may take a node away after a beat's work (`gone 2 after 5`): its copies are
//! dropped, nothing of it runs again, and the host sends its gone notice
//! (`guest.instances.gone`), so each paused call waiting on one of its events ends
//! with `none`. Last, the plan's entry runs on its node, and its `int` is the run's
//! answer.
//!
//! A program is one mod, whose later versions follow `// next version` lines, or
//! several, each after a `// mod <id> [uses <dep>, …]` line as the toy's programs of
//! several mods write them ([`patina_toy::mods`]); a program of several mods
//! releases none. A part of several mods is named by its mod (`bells::Bell`), and so
//! is a body (`lamps::Lamp.report`).
//!
//! A call onto another node's part goes through the host, which runs it in a run of
//! its own about that node ([`patina_link::generic::calls`]); a call back into a
//! node whose run is in progress is refused, and traps its caller. A paused call on
//! one node may wait for a function that waits on another, or for another node's
//! event: the answer crosses between the nodes' runs as the host carries it
//! (`tasks.send`, `deliver`). An event a mod raises about a node is heard by that
//! node's parts, its own mod's first (`mods.raise`, `hear`), each handler in a run of
//! its own, after the run that raised it.
//!
//! The run is the same on each tier: [`interp`] (the PIR interpreter over the front
//! end's output, one world for each mod on each node) and [`wasm`] (the built
//! components' core modules on wasmi, a pool of instances for each mod over the
//! host's copies). Each gives a [`Transcript`]: the lines logged, the answer, and
//! where a fault ended the run.

pub mod build;
pub mod interp;
pub mod wasm;

use std::collections::BTreeSet;

use patina_sema::UnitSig;
pub use patina_toy::run::{Stop, Transcript};

/// A part on a node: its mod's index among the program's mods, and its name.
pub type Carried = (usize, String);

/// Each node, by its handle, with the parts it carries.
pub type Nodes = Vec<(u64, BTreeSet<Carried>)>;

/// What a run does: its nodes, how long the clock beats, and what runs last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Each node, by its handle, with the parts it carries as written (`Bell`, or
    /// `bells::Bell` in a program of several mods), in the order the nodes were made.
    pub nodes: Vec<(u64, Vec<String>)>,
    /// How many beats the clock runs.
    pub beats: u32,
    /// The beats after whose work the mods are reloaded ([`NodeTier::reload`]).
    pub reloads: Vec<u32>,
    /// The beats after whose work the mod's next version is released
    /// ([`NodeTier::release`]), in order.
    pub releases: Vec<u32>,
    /// The nodes taken away, each after a beat's work ([`NodeTier::gone`]): the
    /// beat, then the node.
    pub gone: Vec<(u32, u64)>,
    /// The body run last, on a node: its `int` is the run's answer.
    pub call: Option<(u64, String)>,
}

impl Plan {
    /// The plan a script's header writes: a comment line `// run: node 1 Ringer,
    /// node 2 Bell Lamp, beats 12, reload 3, release 4, gone 2 after 5, call 1
    /// Ringer.report`. `node`, `reload`, `release` and `gone` may be given more than
    /// once, the nodes in the order they are made.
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
                (Some("release"), Some(n)) => plan.releases.push(count("release", n)?),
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

    /// Each node's handle, with the parts it carries, each read among `mods` (each
    /// mod's id and parts): a part named by its mod (`bells::Bell`), or, in a program
    /// of one mod, by itself (`Bell`).
    pub fn carried(&self, mods: &[(&str, &[UnitSig])]) -> Result<Nodes, String> {
        let part = |name: &str| -> Result<Carried, String> {
            let (m, unit) = match name.split_once("::") {
                Some((id, unit)) => {
                    let m = mods.iter().position(|(m, _)| *m == id).ok_or_else(|| {
                        format!("`// run:` names `{name}`, of no mod of the program")
                    })?;
                    (m, unit)
                }
                None if mods.len() == 1 => (0, name),
                None => {
                    return Err(format!(
                        "`// run:` names `{name}`: a program of several mods names a part by its mod (`<mod>::{name}`)"
                    ));
                }
            };
            match mods[m].1.iter().any(|u| u.name == unit) {
                true => Ok((m, unit.to_string())),
                false => Err(format!(
                    "`// run:` names `{name}`, which is no part of the mod"
                )),
            }
        };
        (self.nodes.iter())
            .map(|(h, names)| Ok((*h, names.iter().map(|n| part(n)).collect::<Result<_, _>>()?)))
            .collect()
    }
}

/// The mod a body is of, by its index among `ids` (the program's mods, in order),
/// and the body's name in that mod: `lamps::Lamp.report` names mod `lamps`, and a
/// name without a mod is the one mod's of a program of one.
pub fn entry_of<'e>(ids: &[&str], entry: &'e str) -> Result<(usize, &'e str), String> {
    if let Some((id, body)) = patina_toy::mods::split_entry(entry)
        && let Some(m) = ids.iter().position(|i| *i == id)
    {
        return Ok((m, body));
    }
    match ids.len() {
        1 => Ok((0, entry)),
        _ => Err(format!(
            "`{entry}`: a program of several mods names a body by its mod (`<mod>::{entry}`)"
        )),
    }
}

/// A body the runner runs on each node that carries its part: the part, and the
/// body's name as a tier runs it ([`NodeTier::run`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Body {
    pub part: Carried,
    pub entry: String,
}

/// When the runner runs each body, from the mods' parts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schedule {
    /// Each part's `on start`, in the mods' order, each mod's in its parts'.
    pub starts: Vec<Body>,
    /// Each part's `on beat`.
    pub beats: Vec<Body>,
    /// Each `on every` timer, with its interval in beats.
    pub timers: Vec<(Body, u32)>,
}

impl Schedule {
    /// The schedule of `mods` (each mod's id and parts), at `rate` beats a second.
    /// A body is named by its mod (`lamps::Lamp.start`) in a program of several
    /// mods, else by itself (`Lamp.start`). Each timer runs every whole count of
    /// beats nearest its interval, at least one; fails on a timer whose interval the
    /// core didn't work out ([`patina_sema::interval::Interval::of`]).
    pub fn of(mods: &[(&str, &[UnitSig])], rate: u32) -> Result<Schedule, String> {
        let mut s = Schedule::default();
        for (m, (id, units)) in mods.iter().enumerate() {
            for u in units.iter() {
                for h in &u.handlers {
                    let body = Body {
                        part: (m, u.name.clone()),
                        entry: match mods.len() {
                            1 => h.qualified.clone(),
                            _ => format!("{id}::{}", h.qualified),
                        },
                    };
                    match (h.event.as_str(), h.every.as_deref()) {
                        ("start", _) => s.starts.push(body),
                        ("beat", _) => s.beats.push(body),
                        (_, Some(_)) => {
                            let n = h.interval.map(|i| i.ticks_at(rate)).ok_or_else(|| {
                                format!(
                                    "`{}`: the net runner times a timer whose interval is written from literals, settings, `*` and `/`",
                                    h.qualified
                                )
                            })?;
                            s.timers.push((body, n.max(1)));
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(s)
    }

    /// What runs at beat `beat` (after 0): every part's `on beat`, then the timers
    /// due.
    fn at_beat(&self, beat: u32) -> Vec<Body> {
        let due = self.timers.iter().filter(|(_, n)| beat.is_multiple_of(*n));
        self.beats
            .iter()
            .cloned()
            .chain(due.map(|(b, _)| b.clone()))
            .collect()
    }
}

/// A tier: something that runs mods' bodies by name, each on a node. The runner
/// drives it.
pub trait NodeTier {
    /// Set what `clock.now()` gives.
    fn set_now(&mut self, beat: i64);
    /// Run the body named `entry` (a handler's qualified name, or a function's that
    /// takes nothing, after its mod's id in a program of several: `lamps::Lamp.report`)
    /// on node `node`, then what its run sent handed on: its `int`, or 0.
    fn run(&mut self, node: u64, entry: &str) -> Result<i64, Stop>;
    /// Resume node `node`'s paused calls due at beat `now`, each mod's whose wake
    /// is due, in the mods' order, then what the runs sent handed on
    /// (`resume(handle, now)`).
    fn resume(&mut self, node: u64, now: i64) -> Result<(), Stop>;
    /// The earliest beat a mod last said node `node`'s paused calls are next due
    /// (`tasks.wake`): -1 when none waits, 0 for the next resume.
    fn wake(&self, node: u64) -> i64;
    /// Every node's copies kept as the host keeps them, fresh instances made, and
    /// the copies read back there: what a host does across a save of its game.
    fn reload(&mut self) -> Result<(), String>;
    /// The mod's next version released: its build taken up over the copies the host
    /// keeps, then the module's `upgrade(handle)` called for each node in turn. When
    /// one faults, the release is refused: every copy is as it was, the version
    /// running runs on, and the next release takes up the version after. When none
    /// does, what the upgrades raised is handed on. The
    /// refusal gives the node whose upgrade faulted (where and why in
    /// [`NodeTier::take_fault`]).
    fn release(&mut self) -> Result<(), (u64, Stop)>;
    /// Node `node` taken away: its copies, wakes and keys dropped, then its gone
    /// notice sent ([`patina_ir::carrier_gone_key`], no values) to each node whose
    /// paused calls listen for it, a run of its own each.
    fn gone(&mut self, node: u64) -> Result<(), Stop>;
    /// The lines logged since the last call, in order.
    fn take_lines(&mut self) -> Vec<String>;
    /// Where and why the last run that faulted did, as the module said it through
    /// `log.fault` (`scripts/main.pta:9: …`), if it said.
    fn take_fault(&mut self) -> Option<String>;
    /// The handlers that faulted, of what the runs since the last call raised, each
    /// where and why. Each undid its own run alone: the run that raised the event is
    /// kept, and its other handlers ran.
    fn take_faulted(&mut self) -> Vec<String>;
}

/// Drive `tier` through `plan`, running each body when the schedule of the version
/// running says (`schedules`: the first version's, then each a release takes up),
/// on the nodes that carry its part (`nodes`).
pub fn drive(
    tier: &mut dyn NodeTier,
    schedules: &[Schedule],
    plan: &Plan,
    nodes: &Nodes,
) -> Result<Transcript, String> {
    if schedules.len() != plan.releases.len() + 1 {
        return Err(format!(
            "the plan releases {} versions after the first and the program has {}",
            plan.releases.len(),
            schedules.len() - 1
        ));
    }
    let mut nodes = nodes.clone();
    let mut t = Transcript::default();
    tier.set_now(0);
    // The version running, and the one the next release takes up.
    let (mut running, mut next) = (0, 1);
    let mut due = schedules[running].starts.clone();
    let mut beat = 0;
    loop {
        for (node, carried) in &nodes {
            for body in due.iter().filter(|b| carried.contains(&b.part)) {
                let r = tier.run(*node, &body.entry);
                let at = || format!("{} on node {node}", body.entry);
                if !keep(tier, &mut t, r.map(|_| ()), at)? {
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
        for _ in plan.releases.iter().filter(|at| **at == beat) {
            match tier.release() {
                Ok(()) => {
                    t.lines.extend(tier.take_lines());
                    t.lines.push("~ released".into());
                    t.faults.extend(tier.take_faulted());
                    if !t.faults.is_empty() {
                        return Ok(t);
                    }
                    running = next;
                }
                Err((node, Stop::Fault)) => {
                    // What the refused release's upgrades logged is undone with it.
                    let undone =
                        tier.take_lines()
                            .into_iter()
                            .map(|l| match l.starts_with("undone: ") {
                                true => l,
                                false => format!("undone: {l}"),
                            });
                    t.lines.extend(undone);
                    let why = tier.take_fault().unwrap_or_default();
                    t.lines.push(format!(
                        "~ the release is refused: node {node}'s upgrade faulted: {why}"
                    ));
                }
                Err((_, Stop::Broken(e))) => return Err(e),
            }
            next += 1;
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
        due = schedules[running].at_beat(beat);
    }
    if let Some((node, entry)) = &plan.call {
        let r = tier.run(*node, entry);
        t.answer = r.as_ref().ok().copied();
        keep(tier, &mut t, r.map(|_| ()), || {
            format!("{entry} on node {node}")
        })?;
    }
    Ok(t)
}

/// What one run and the handlers of what it raised logged kept: false when one faulted (the transcript says where).
fn keep(
    tier: &mut dyn NodeTier,
    t: &mut Transcript,
    r: Result<(), Stop>,
    at: impl FnOnce() -> String,
) -> Result<bool, String> {
    t.lines.extend(tier.take_lines());
    t.faults.extend(tier.take_faulted());
    match r {
        Ok(()) => Ok(t.faults.is_empty()),
        Err(Stop::Fault) => {
            t.faults.push(match tier.take_fault() {
                Some(why) => format!("{}: {why}", at()),
                None => at(),
            });
            Ok(false)
        }
        Err(Stop::Broken(e)) => Err(e),
    }
}
