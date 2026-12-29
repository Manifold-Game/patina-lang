//! The toy runner: what the toy host does with a mod.
//!
//! A run follows a [`Plan`]. First every actor's `on start` runs, in the order the
//! mod declares them. Then the clock ticks: at each tick (1, 2, …) `clock.now()`
//! gives the tick, every actor's `on tick` runs, then each `on every` timer whose
//! interval the tick completes. After a tick's bodies (and after the starts, at
//! tick 0), the mod's paused calls are resumed when the tick has reached the wake
//! the mod last gave (`tasks.wake`); the toy has ten ticks a second, so `wait 1s`
//! is ten ticks. A plan may reload the mod after a tick's work: its state saved,
//! a fresh instance made and the state loaded there. A plan may fire the host's
//! events after a tick's bodies (`fire 3 knock 2 ada`: at tick 3, `knock` with
//! the values `2` and `ada`), before the tick's paused calls resume: the event's
//! handlers hear it, and the calls that wait for it wake. A plan may swap the mod's
//! code after a tick's work (`swap 4`), as a host does when a script is saved while
//! the mod runs: the program's next version ([`versions`]) takes over the running
//! state, its vars carried by name ([`patina_link::carry`]: the transcript says
//! what became of each that changed, `~ …`) and its paused calls where the new
//! build has their wait sites (M4). A plan may take the mod's carrier away for a
//! stretch of ticks (`away 3 12`: ticks 3 to 12), as a host does when what a mod's
//! units are on leaves the world for a while: nothing of the mod runs then, its
//! timers, its paused calls and the events fired at it included, and going away
//! cancels nothing; back, a paused call whose time has come wakes once. Last, the
//! plan's entry runs, and its `int` is the run's answer. What a body `emit`s is
//! heard after it by every handler of the event ([`patina_link::generic`] says the
//! order); a `saved` var is read from the store
//! when the mod starts and written back after every body.
//!
//! A stock (the toy's conserved amount, `stock Coins`) is kept in the toy's ledger
//! ([`ledger`]): every body's run is a transaction of it, and a run that faults
//! keeps nothing of it.
//!
//! The run is the same on either tier, [`interp`] (the PIR interpreter over the
//! front end's output) and [`wasm`] (the built component's core module on wasmi),
//! and each gives a [`Transcript`]: the lines printed, the answer and the store.
//! The two must agree; the conformance tests hold them to it.
//!
//! Timers: an interval is read from how the timer is written, in whole ticks
//! (`on every 3t`). The toy has no other clock, and its runner refuses a mod with
//! another interval.

pub mod entered;
pub mod interp;
pub mod ledger;
pub mod outbox;
pub mod stage;
pub mod store;
pub mod values;
pub mod wasm;

use std::collections::BTreeMap;
use std::fmt::Write as _;

use patina_sema::UnitSig;

/// What a run does after every actor's `on start`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// How many ticks the clock runs.
    pub ticks: u32,
    /// The body run last, by its qualified name (`Counter.total`), whose `int` is the
    /// run's answer.
    pub call: Option<String>,
    /// The ticks after whose work the mod is reloaded ([`Tier::reload`]).
    pub reloads: Vec<u32>,
    /// The host's events fired, each after its tick's bodies ([`Tier::fire`]).
    pub fires: Vec<Fire>,
    /// The ticks after whose work the mod takes up its next version, and how: its
    /// code swapped in ([`Tier::swap`]), or the version released ([`Tier::release`]).
    pub nexts: Vec<(u32, Next)>,
    /// Mods of several ([`crate::mods`]) loaded as if their manifest didn't declare
    /// a dependency their build used: each mod, and the dependency.
    pub undeclared: Vec<(String, String)>,
    /// Stretches of ticks, first and last, when the mod's carrier is away: nothing
    /// of the mod runs at them, and an event fired at one isn't heard.
    pub away: Vec<(u32, u32)>,
}

/// How a plan takes up a program's next version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Its code swapped in while the mod runs, the running state carried
    /// (`swap 4`).
    Swap,
    /// Released: a fresh instance of it, which reads what the host's store keeps,
    /// and runs its `on start` (`release 4`).
    Release,
}

/// The line that starts a program's next version: what a plan's `swap` or
/// `release` takes up.
pub const NEXT_VERSION: &str = "// next version";

/// A program's versions: its text cut at each line that says [`NEXT_VERSION`]. A
/// program with no such line is one version.
pub fn versions(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    for line in text.split_inclusive('\n') {
        if line.trim() == NEXT_VERSION {
            out.push(String::new());
        } else if let Some(last) = out.last_mut() {
            last.push_str(line);
        }
    }
    out
}

/// One version of a mod, as the runner drives it: when it runs each body, and its
/// units' vars as the next version reads them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Version {
    pub schedule: Schedule,
    pub shapes: Vec<patina_link::carry::UnitShape>,
    /// Its waits: where a paused call may be stopped.
    pub waits: Vec<patina_link::carry::WaitShape>,
}

/// One of the host's events, fired by a plan.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fire {
    /// The tick after whose bodies it is fired.
    pub tick: u32,
    /// The event, as the toy's `surface.events` names it.
    pub event: String,
    /// Its values as written (`2`, `ada`), read by the types the event declares.
    pub values: Vec<String>,
}

impl Fire {
    /// The event's values as the bytes `fire` takes, read by the types the toy's
    /// `surface.events` declares for it.
    pub fn payload(&self) -> Result<Vec<u8>, String> {
        let surface = crate::ToyHost.bundle().description.surface;
        let decl = surface
            .events
            .get(&self.event)
            .ok_or_else(|| format!("the toy fires no event `{}`", self.event))?;
        if decl.values.len() != self.values.len() {
            return Err(format!(
                "`{}` carries {} values, and the plan gives {}",
                self.event,
                decl.values.len(),
                self.values.len()
            ));
        }
        let mut p = patina_link::generic::Payload::new();
        for ((name, ty), v) in decl.values.iter().zip(&self.values) {
            let bad = || {
                format!(
                    "`{}`'s `{name}` is a `{ty}`, and `{v}` is not one",
                    self.event
                )
            };
            p = match ty.as_str() {
                "int" => p.int(v.parse().map_err(|_| bad())?),
                "float" | "time" | "distance" | "angle" | "speed" => {
                    p.float(v.parse().map_err(|_| bad())?)
                }
                "bool" => p.bool(v.parse().map_err(|_| bad())?),
                "string" => p.string(v),
                _ => return Err(bad()),
            };
        }
        Ok(p.into_bytes())
    }
}

impl Plan {
    /// The plan a script's header writes: a comment line `// run: ticks 3, reload
    /// 2, fire 1 knock 2 ada, swap 2, away 4 6, call Counter.total` (any part may be
    /// left out, and `reload`, `fire`, `swap` and `away` given more than once). No
    /// such line runs only the starts.
    pub fn of_script(text: &str) -> Result<Plan, String> {
        let mut plan = Plan::default();
        let Some(line) = text.lines().find_map(|l| l.trim().strip_prefix("// run:")) else {
            return Ok(plan);
        };
        for part in line.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            match part.split_once(' ') {
                Some(("ticks", n)) => {
                    plan.ticks = n
                        .trim()
                        .parse()
                        .map_err(|_| format!("`// run:` ticks `{n}` is no count"))?;
                }
                Some(("call", name)) => plan.call = Some(name.trim().to_string()),
                Some(("fire", rest)) => {
                    let mut words = rest.split_whitespace();
                    let tick = words
                        .next()
                        .and_then(|t| t.parse().ok())
                        .ok_or_else(|| format!("`// run:` fire `{rest}` names no tick"))?;
                    let event = words
                        .next()
                        .ok_or_else(|| format!("`// run:` fire `{rest}` names no event"))?;
                    plan.fires.push(Fire {
                        tick,
                        event: event.to_string(),
                        values: words.map(str::to_string).collect(),
                    });
                }
                Some((how @ ("swap" | "release"), n)) => plan.nexts.push((
                    n.trim()
                        .parse()
                        .map_err(|_| format!("`// run:` {how} `{n}` is no tick"))?,
                    if how == "swap" {
                        Next::Swap
                    } else {
                        Next::Release
                    },
                )),
                Some(("undeclare", rest)) => {
                    let (m, dep) = rest.trim().split_once(' ').ok_or_else(|| {
                        format!("`// run:` undeclare `{rest}` names no mod and dependency")
                    })?;
                    plan.undeclared
                        .push((m.to_string(), dep.trim().to_string()));
                }
                Some(("away", rest)) => {
                    let ticks: Vec<u32> = rest
                        .split_whitespace()
                        .map(|t| t.parse())
                        .collect::<Result<_, _>>()
                        .map_err(|_| format!("`// run:` away `{rest}` is no ticks"))?;
                    match ticks.as_slice() {
                        [from, to] if from <= to && *from > 0 => plan.away.push((*from, *to)),
                        _ => {
                            return Err(format!(
                                "`// run:` away `{rest}` names its first tick (after 0) and its last"
                            ));
                        }
                    }
                }
                Some(("reload", n)) => plan.reloads.push(
                    n.trim()
                        .parse()
                        .map_err(|_| format!("`// run:` reload `{n}` is no tick"))?,
                ),
                _ => return Err(format!("`// run:` doesn't know `{part}`")),
            }
        }
        Ok(plan)
    }
}

/// What a run showed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Transcript {
    /// Every line printed, in order: by the core's `print` or `console.print`.
    pub lines: Vec<String>,
    /// The plan's entry's answer.
    pub answer: Option<i64>,
    /// The bodies that faulted (each its qualified name, then where and why), and
    /// nothing after them ran: the run the toy started, or the handlers of what it
    /// raised, each of which leaves the rest to run.
    pub faults: Vec<String>,
    /// The store when the run ended.
    pub store: crate::run::store::Store,
    /// The ledger's cells when the run ended: each that holds a stock.
    pub ledger: BTreeMap<String, i64>,
    /// The host refused to load the mods together, and nothing ran: why.
    pub refused: Option<String>,
}

impl Transcript {
    /// The transcript as text, as a conformance case's `.out` file writes it: the
    /// lines, then `= <answer>`, `! fault in <body>` for each that faulted, `store <key> = <value>` for
    /// each key kept and `ledger <cell> = <count>` for each cell that holds a stock;
    /// `! refused: <why>` alone when the mods weren't loaded.
    pub fn render(&self) -> String {
        let mut out = String::new();
        if let Some(why) = &self.refused {
            let _ = writeln!(out, "! refused: {why}");
        }
        for l in &self.lines {
            let _ = writeln!(out, "{l}");
        }
        if let Some(a) = self.answer {
            let _ = writeln!(out, "= {a}");
        }
        for f in &self.faults {
            let _ = writeln!(out, "! fault in {f}");
        }
        for (k, v) in &self.store {
            let _ = writeln!(out, "store {k} = {v}");
        }
        for (k, v) in &self.ledger {
            let _ = writeln!(out, "ledger {k} = {v}");
        }
        out
    }
}

/// When the runner runs each body, from the mod's units.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schedule {
    /// Each actor's `on start`, by its handler's qualified name, in the mod's order.
    pub starts: Vec<String>,
    /// Each actor's `on tick`.
    pub ticks: Vec<String>,
    /// Each `on every` timer, with its interval in ticks.
    pub timers: Vec<(String, u32)>,
    /// Every body a plan may call: each handler and function that is given
    /// nothing, by its qualified name.
    pub entries: std::collections::BTreeSet<String>,
}

impl Schedule {
    /// The schedule of a mod's units. Each timer runs every whole count of the toy's
    /// ticks nearest its interval, at least one; fails on a timer whose interval the
    /// core didn't work out ([`patina_sema::interval::Interval::of`]).
    pub fn of(units: &[UnitSig]) -> Result<Schedule, String> {
        let rate = crate::ToyHost.rate();
        let mut s = Schedule::default();
        for u in units {
            for f in &u.fns {
                if f.of_handler.is_none() && f.params.is_empty() {
                    s.entries.insert(f.qualified.clone());
                }
            }
            for h in &u.handlers {
                if h.params.is_empty() {
                    s.entries.insert(h.qualified.clone());
                }
                let Some(every) = &h.every else { continue };
                if every == "start" && h.event == "start" {
                    s.starts.push(h.qualified.clone());
                } else if h.event == "tick" {
                    s.ticks.push(h.qualified.clone());
                } else {
                    // The interval the core worked out, run every whole count of the
                    // toy's ticks nearest it (10 a second): `on every 1s` every tenth.
                    let n = h.interval.map(|i| i.ticks_at(rate)).ok_or_else(|| {
                        format!(
                            "`{}`: the toy times a timer whose interval is written from literals, settings, `*` and `/`",
                            h.qualified
                        )
                    })?;
                    s.timers.push((h.qualified.clone(), n));
                }
            }
        }
        Ok(s)
    }
}

/// Why a body didn't end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// It faulted (a fault the code foresaw, or one of wasm's traps): the run ends.
    Fault,
    /// The runner or the tier could not run it: the mod or the host is wrong.
    Broken(String),
}

/// A tier: something that runs a mod's bodies by name. The runner drives it.
pub trait Tier {
    /// Set what `clock.now()` gives.
    fn set_now(&mut self, tick: i64);
    /// Run the body named `entry` (a handler's qualified name, or a function's that
    /// takes nothing), and save the persisted vars, then each handler of what it
    /// raised, a run of its own: its `int`, or 0.
    fn run(&mut self, entry: &str) -> Result<i64, Stop>;
    /// Resume the mod's paused calls that are due at tick `now`, and save the
    /// persisted vars (`resume(now)`), then the handlers of what they raised.
    fn resume(&mut self, now: i64) -> Result<(), Stop>;
    /// Fire the host's event `event` with the values `payload` holds (as
    /// [`Fire::payload`] writes them): its handlers and what they raise, the paused
    /// calls that wait for it woken, and the persisted vars saved (`fire(event,
    /// payload)`).
    fn fire(&mut self, event: &str, payload: &[u8]) -> Result<(), Stop>;
    /// The tick the mod last said its paused calls are next due (`tasks.wake`): -1
    /// when none waits, 0 for the next resume.
    fn wake(&self) -> i64;
    /// Save the mod's state, make a fresh instance and load the state there, as a
    /// host does across a save of its game (`save-state`, `load-state`).
    fn reload(&mut self) -> Result<(), String>;
    /// Swap the mod's code for its next version's, its state carried over: what a
    /// host does when a script is saved while the mod runs. The built tiers save the
    /// state, make an instance of the next build and load the state there, whose
    /// decoders carry it ([`patina_link::carry`]), and the ledger's cells of each
    /// var the new version renamed move with it (`moves`, the module's own names).
    fn swap(&mut self, moves: &[patina_link::carry::CellMove]) -> Result<(), String>;
    /// Set the next version aside, unrun: the host refused to swap it in (it would
    /// lose conserved amounts), and the mod runs on as it was.
    fn decline(&mut self) -> Result<(), String>;
    /// Release the next version: a fresh instance of its build, as a host starts a
    /// new release of the mod. Only what the host's store keeps goes over (the
    /// persisted vars and the version they were kept at), and the new build upgrades
    /// what an older release kept ([`patina_link::generic::releases`]); the running
    /// state and the paused calls don't.
    fn release(&mut self) -> Result<(), String>;
    /// The lines printed since the last call, in order.
    fn take_lines(&mut self) -> Vec<String>;
    /// Why the last run faulted, and where (`scripts/main.pta:9: …`), as the module
    /// said it through `guest.fault` before it trapped; `None` when it said nothing
    /// (one of wasm's own traps).
    fn take_fault(&mut self) -> Option<String>;
    /// The handlers that faulted, of what the runs since the last call raised, each
    /// where and why ([`outbox::Outbox::take_faults`]). Each undid its own run alone:
    /// the run that raised the event is kept, and its other handlers ran.
    fn take_faulted(&mut self) -> Vec<String>;
    /// The store as it is now.
    fn store(&self) -> crate::run::store::Store;
    /// The ledger's cells as they are now ([`ledger::Ledger::cells`]).
    fn ledger(&self) -> BTreeMap<String, i64>;
}

impl Transcript {
    /// The run ended: the store and the ledger as `tier` keeps them now.
    fn close(mut self, tier: &dyn Tier) -> Transcript {
        self.store = tier.store();
        self.ledger = tier.ledger();
        self
    }

    /// Keep what a run the toy started, `what`, and the handlers of what it raised
    /// showed: the lines printed, and each fault. What the run gave, and whether
    /// the plan goes on: it ends at a fault.
    fn keep<T>(
        &mut self,
        tier: &mut dyn Tier,
        r: Result<T, Stop>,
        what: impl FnOnce() -> String,
    ) -> Result<(Option<T>, bool), String> {
        self.lines.extend(tier.take_lines());
        self.faults.extend(tier.take_faulted());
        let given = match r {
            Ok(v) => Some(v),
            Err(Stop::Fault) => {
                self.faults.push(faulted(what(), tier));
                None
            }
            Err(Stop::Broken(e)) => return Err(e),
        };
        Ok((given, self.faults.is_empty()))
    }
}

/// A run that faulted is undone, and the lines it printed still show, each marked
/// `undone: ` [Debugging].
pub fn mark_undone(lines: &mut [String]) {
    for l in lines {
        l.insert_str(0, "undone: ");
    }
}

/// Drive `tier` through `plan`, running each body when `schedule` says.
pub fn drive(tier: &mut dyn Tier, schedule: &Schedule, plan: &Plan) -> Result<Transcript, String> {
    let one = Version {
        schedule: schedule.clone(),
        ..Version::default()
    };
    drive_versions(tier, std::slice::from_ref(&one), plan)
}

/// Drive `tier` through `plan`, running each body when the version running says:
/// the first, then the next at each of the plan's swaps.
pub fn drive_versions(
    tier: &mut dyn Tier,
    versions: &[Version],
    plan: &Plan,
) -> Result<Transcript, String> {
    let (Some(first), Some(last)) = (versions.first(), versions.get(plan.nexts.len())) else {
        return Err(format!(
            "the plan takes up {} versions after the first and the program has {}",
            plan.nexts.len(),
            versions.len()
        ));
    };
    // The version the plan takes up next is `at + 1`; the one that runs, `running`
    // (a swap the host refuses leaves the one before).
    let (mut at, mut running) = (0, 0);
    let mut schedule = &first.schedule;
    if let Some(call) = &plan.call
        && !last.schedule.entries.contains(call)
    {
        return Err(format!(
            "the mod has no `{call}` to call: a handler or a function that is given nothing"
        ));
    }
    let mut t = Transcript::default();
    tier.set_now(0);
    let mut due: Vec<&str> = schedule.starts.iter().map(String::as_str).collect();
    let mut tick = 0;
    loop {
        // Away, nothing of the mod runs: its bodies, the events fired at it, its
        // paused calls.
        let away = plan
            .away
            .iter()
            .any(|(from, to)| (*from..=*to).contains(&tick));
        if away {
            due = Vec::new();
        }
        for entry in due {
            if !step(tier, &mut t, entry)?.1 {
                return Ok(t.close(tier));
            }
        }
        for f in plan.fires.iter().filter(|f| f.tick == tick && !away) {
            if !fire(tier, &mut t, f)? {
                return Ok(t.close(tier));
            }
        }
        if !away && !resume(tier, &mut t, i64::from(tick))? {
            return Ok(t.close(tier));
        }
        if plan.reloads.contains(&tick) {
            tier.reload()?;
        }
        for (_, how) in plan.nexts.iter().filter(|(at, _)| *at == tick) {
            let (old, new) = (&versions[running], &versions[at + 1]);
            at += 1;
            if *how == Next::Release {
                running = at;
                schedule = &new.schedule;
                t.lines.push("~ released".into());
                tier.release()?;
                for entry in &schedule.starts {
                    if !step(tier, &mut t, entry)?.1 {
                        return Ok(t.close(tier));
                    }
                }
                continue;
            }
            let notes = patina_link::carry::carry(&old.shapes, &new.shapes)
                .into_iter()
                .chain(patina_link::carry::paused_dropped(&old.waits, &new.waits));
            let moves = match patina_link::carry::cell_moves(&old.shapes, &new.shapes) {
                Ok(moves) => moves,
                Err(why) => {
                    t.lines
                        .extend(why.iter().map(|w| format!("~ the swap is refused: {w}")));
                    tier.decline()?;
                    continue;
                }
            };
            running = at;
            schedule = &new.schedule;
            for note in notes {
                t.lines.push(format!("~ {}", note.message()));
            }
            for m in &moves {
                t.lines
                    .push(format!("~ `{}`'s cells are `{}`'s now", m.from, m.to));
            }
            tier.swap(&moves)?;
        }
        if tick == plan.ticks {
            break;
        }
        tick += 1;
        tier.set_now(i64::from(tick));
        due = schedule.ticks.iter().map(String::as_str).collect();
        due.extend(
            schedule
                .timers
                .iter()
                .filter(|(_, every)| tick % every == 0)
                .map(|(s, _)| s.as_str()),
        );
    }
    if let Some(call) = &plan.call {
        t.answer = step(tier, &mut t, call)?.0;
    }
    Ok(t.close(tier))
}

/// Resume the paused calls due at `tick`, if the mod's wake has come, keeping what
/// they printed: false when one faulted (the transcript says so).
fn resume(tier: &mut dyn Tier, t: &mut Transcript, tick: i64) -> Result<bool, String> {
    if !(0..=tick).contains(&tier.wake()) {
        return Ok(true);
    }
    let r = tier.resume(tick);
    let what = || format!("a call resumed at tick {tick}");
    Ok(t.keep(tier, r, what)?.1)
}

/// Fire one of the host's events, keeping what its hearers printed: false when one
/// faulted (the transcript says so).
fn fire(tier: &mut dyn Tier, t: &mut Transcript, f: &Fire) -> Result<bool, String> {
    let r = tier.fire(&f.event, &f.payload()?);
    let what = || format!("`{}` fired at tick {}", f.event, f.tick);
    Ok(t.keep(tier, r, what)?.1)
}

/// Why a run stopped whose calls nested too deep.
pub const TOO_DEEP: &str = "calls nested too deep: does a function call itself without end?";
/// Why a run stopped that never would have.
pub const TOO_LONG: &str = "the run was stopped, as it was still going after two thousand million steps: does a loop never end?";
/// Why a run stopped that had no memory left.
pub const TOO_BIG: &str =
    "the run used all the memory it may, 2 GiB: does a list, a map or a string keep growing?";
/// How much memory a module that ran out of it has at the least.
pub const LOTS: usize = 1 << 30;

/// What faulted, then where and why when the module said (`Bank.tick:
/// scripts/main.pta:9: split of 10 from a value that holds 5`).
fn faulted(what: String, tier: &mut dyn Tier) -> String {
    match tier.take_fault() {
        Some(why) => format!("{what}: {why}"),
        None => what,
    }
}

/// Run one body, keeping what it and the handlers of what it raised printed: its
/// answer (none when it faulted), and whether the plan goes on.
fn step(
    tier: &mut dyn Tier,
    t: &mut Transcript,
    entry: &str,
) -> Result<(Option<i64>, bool), String> {
    let r = tier.run(entry);
    t.keep(tier, r, || entry.to_string())
}
