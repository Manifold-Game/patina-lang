//! Tier 1: the PIR interpreter over the front end's output, with the toy host's
//! members answered in Rust.
//!
//! The script is checked and lowered by [`patina_interp::front::Front`] over the
//! toy prelude, with no backend, and run by [`patina_interp::world::World`]: one
//! copy of each actor, every var at its starting value. This tier answers what the
//! generic backend's glue would ask the host (`Console.print`, `Store.get`,
//! `Store.set`, `Clock.now`, `Task.cancel`) and does itself what the backend's link
//! adds: a `saved` var's load and save, hearing what a body raised, and resuming
//! paused calls (the world's tasks, resumed as the backend's pass resumes them).
//! It shares no code with [`super::wasm`] past the front end, so where they
//! disagree one is wrong. It has no instance to save: a reload keeps its world,
//! and the other tiers show that their saved bytes carry the same run.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use patina_interp::front::Compiled;
use patina_interp::world::{Resumed, World};
use patina_interp::{Memory, Trap, Val};
use patina_sema::{Assets, Diagnostic, Ty};

use super::{Stop, Tier};
use crate::ToyHost;

/// Why a script didn't compile for this tier.
#[derive(Debug)]
pub enum Refused {
    /// The front end's diagnostics: the script's mistakes.
    Mistakes(Vec<Diagnostic>),
    /// What the tier adds to the PIR couldn't be made.
    Broken(String),
}

/// Check and lower one script for this tier.
pub fn compile(src: &str) -> Result<Compiled, Refused> {
    let checked = ToyHost.front().check_with(src, &Assets::default());
    let Some(mut c) = checked.compiled else {
        return Err(Refused::Mistakes(checked.diagnostics));
    };
    // What a call through a trait value asks of a backend, made as the generic
    // backend makes it.
    patina_link::generic::trait_fns(&mut c.module, &c.prelude).map_err(Refused::Broken)?;
    Ok(c)
}

/// What the toy's members read and write.
#[derive(Default)]
struct Host {
    lines: Vec<String>,
    store: BTreeMap<String, i64>,
    now: i64,
    /// The tasks `Task.cancel` was given since the world last took them.
    cancels: Vec<i64>,
}

/// A body a name runs, and what it gives back.
struct Runs {
    /// The function its code was lowered as.
    body: String,
    /// It gives back an `int` that can't fail: the run's answer.
    gives_int: bool,
}

/// A compiled script, running.
pub struct Interp<'c> {
    world: World<'c>,
    host: Rc<RefCell<Host>>,
    /// Each body a run may name, by the name.
    entries: BTreeMap<String, Runs>,
    /// The handlers of each event (its unit's name and its own), in the mod's
    /// order, each with how many of the event's values it takes.
    heard: BTreeMap<(String, String), Vec<(String, usize)>>,
    /// The persisted vars: each unit's name, the var's, and its key.
    saved: Vec<(String, String, String)>,
    /// How much of the world's log the runner has read.
    seen: usize,
    /// Each waiting timer's code (`<timer>#body`, by its function id): its unit and
    /// the hidden var that holds its task, let go when the task ends (T5).
    timers: BTreeMap<u32, (String, String)>,
}

/// Why body `body` stopped, from the world's trap.
fn stop(t: Trap, body: &str) -> Stop {
    match t {
        Trap::Host(e) => Stop::Broken(e),
        Trap::OutOfFuel => Stop::Broken(format!("`{body}` never ends")),
        _ => Stop::Fault,
    }
}

/// A string the code handed over, as its pointer and length.
fn text(mem: &Memory, p: Val, n: Val) -> String {
    match mem.read(p.i32() as u32, n.i32() as u32) {
        Ok(b) => String::from_utf8_lossy(b).into_owned(),
        Err(_) => String::new(),
    }
}

impl<'c> Interp<'c> {
    /// The script `c`, with the store as `store` holds it: its persisted vars read
    /// from it.
    pub fn new(c: &'c Compiled, store: BTreeMap<String, i64>) -> Interp<'c> {
        let host = Rc::new(RefCell::new(Host {
            store,
            ..Host::default()
        }));
        let mut world = World::new(c);
        world.m.host.rate = i64::from(ToyHost.rate());
        let h = host.clone();
        world.m.host.hook = Some(Box::new(move |name, args, mem| {
            let mut h = h.borrow_mut();
            match name {
                "Console.print" => {
                    h.lines.push(text(mem, args[0], args[1]));
                    Some(vec![])
                }
                "Store.get" => Some(match h.store.get(&text(mem, args[0], args[1])) {
                    Some(v) => vec![Val::I32(1), Val::I64(*v)],
                    None => vec![Val::I32(0), Val::I64(0)],
                }),
                "Store.set" => {
                    h.store.insert(text(mem, args[0], args[1]), args[2].i64());
                    Some(vec![])
                }
                "Clock.now" => Some(vec![Val::I64(h.now)]),
                "Task.cancel" => {
                    h.cancels.push(args[0].i64());
                    Some(vec![])
                }
                _ => None,
            }
        }));
        let h = host.clone();
        world.m.host.on_print = Some(Box::new(move |_, line| {
            h.borrow_mut().lines.push(line.to_string());
        }));

        let mut entries = BTreeMap::new();
        let mut heard: BTreeMap<(String, String), Vec<(String, usize)>> = BTreeMap::new();
        let mut saved = Vec::new();
        let mut timers = BTreeMap::new();
        for (ci, u) in c.components.iter().enumerate() {
            for h in u.handlers.iter().filter(|h| h.every.is_some()) {
                let body = patina_sema::items::timer_body_name(&h.qualified);
                let var = patina_sema::items::timer_task_var(&h.qualified);
                if u.fns.iter().any(|f| f.qualified == body) && u.vars.iter().any(|v| v.name == var)
                {
                    let id = patina_ir::suspend::function_id(&body);
                    timers.insert(id, (u.name.clone(), var));
                }
            }
            for b in c.bodies.iter().filter(|b| b.component == ci) {
                // A timer's code is named by its handler (`Counter.tick`).
                let name = u
                    .fns
                    .iter()
                    .find(|f| f.qualified == b.qualified)
                    .and_then(|f| f.timer)
                    .map_or(b.qualified.clone(), |h| u.handlers[h].qualified.clone());
                let gives_int = b.typed.ret == Ty::Int
                    && b.typed.fails.is_none()
                    && b.lowered.function.results.len() == 1;
                entries.insert(
                    name,
                    Runs {
                        body: b.qualified.clone(),
                        gives_int,
                    },
                );
            }
            for h in &u.handlers {
                let (Some(event), Some(b)) = (
                    &h.script,
                    c.bodies.iter().find(|b| b.qualified == h.qualified),
                ) else {
                    continue;
                };
                let takes =
                    b.lowered.function.params.len() - patina_ir::lower::HANDLER_PREFIX.len();
                heard
                    .entry(event.clone())
                    .or_default()
                    .push((b.qualified.clone(), takes));
            }
            for v in u.vars.iter().filter(|v| v.persist) {
                let key = patina_link::generic::guest::key(u, &v.name);
                saved.push((u.name.clone(), v.name.clone(), key));
            }
        }
        let mut me = Interp {
            world,
            host,
            entries,
            heard,
            saved,
            seen: 0,
            timers,
        };
        for (unit, var, key) in me.saved.clone() {
            let kept = me.host.borrow().store.get(&key).copied();
            if let Some(v) = kept {
                me.world.set_var(&unit, &var, &[Val::I64(v)]);
            }
        }
        me
    }

    /// Call body `body` with the values `args`, as the world runs a body.
    fn call(&mut self, body: &str, args: &[Val]) -> Result<Vec<Val>, Stop> {
        self.world.m.fuel = 10_000_000;
        let out = self.world.call(body, args).map_err(|t| stop(t, body));
        self.settle();
        out
    }

    /// The tasks a body started join the world's, and the ones it cancelled are
    /// marked: both are seen at the next resume.
    fn settle(&mut self) {
        let started: Vec<_> = self.world.m.host.spawned.drain(..).collect();
        self.world.tasks.extend(started);
        let cancels = std::mem::take(&mut self.host.borrow_mut().cancels);
        for id in cancels {
            self.world.cancel(id);
        }
    }

    /// The backend's pass ([`patina_link::generic::paused`]): the tasks due at `now`,
    /// chosen before any runs, each resumed in the order they were started. One that
    /// ended lets its waiting timer go (T5).
    fn pass(&mut self, now: i64) -> Result<(), Stop> {
        self.world.m.host.now = now;
        let due: Vec<i64> = (self.world.tasks.iter())
            .filter(|t| t.fresh || t.cancelled || t.every || (0..=now).contains(&t.wake_at))
            .map(|t| t.id)
            .collect();
        for id in due {
            let Some(task) = self.world.tasks.iter().find(|t| t.id == id) else {
                continue;
            };
            let outer = task.stack.first().map(|f| f.function);
            self.world.m.fuel = 10_000_000;
            let r = self.world.resume(id).map_err(|t| stop(t, "a resumed call"));
            self.settle();
            if let (Resumed::Finished | Resumed::Cancelled, Some((unit, var))) =
                (r?, outer.and_then(|f| self.timers.get(&f)))
            {
                self.world.set_var(unit, var, &[Val::I64(0)]);
            }
        }
        Ok(())
    }

    /// After a run or a resume: what it raised heard, and the persisted vars saved.
    fn finish(&mut self) -> Result<(), Stop> {
        self.hear()?;
        for (unit, var, key) in &self.saved {
            let v = self.world.int(unit, var);
            self.host.borrow_mut().store.insert(key.clone(), v);
        }
        Ok(())
    }

    /// Hear every event raised since the log was last read: each one's handlers,
    /// in turn, and what they raise after. What a nested run raised is dropped when
    /// the run failed: its begin marks the queue's length, its end cuts back to it.
    fn hear(&mut self) -> Result<(), Stop> {
        let mut queue = VecDeque::new();
        let mut marks = Vec::new();
        loop {
            let log = &self.world.m.host.log;
            while self.seen < log.len() {
                let e = &log[self.seen];
                self.seen += 1;
                match e.name.as_str() {
                    "run_begin" => marks.push(queue.len()),
                    "run_end" => {
                        let mark = marks.pop().unwrap_or(0);
                        if e.args.first().is_some_and(|ok| ok.i32() == 0) {
                            queue.truncate(mark);
                        }
                    }
                    name => {
                        if let Some((unit, event)) =
                            name.strip_prefix("emit:").and_then(|n| n.split_once('.'))
                        {
                            // The subject first, then the values the event carries.
                            let args = e.args[1..].to_vec();
                            queue.push_back(((unit.to_string(), event.to_string()), args));
                        }
                    }
                }
            }
            let Some((event, args)) = queue.pop_front() else {
                return Ok(());
            };
            for (body, takes) in self.heard.get(&event).cloned().unwrap_or_default() {
                self.call(&body, &args[..takes])?;
            }
        }
    }
}

impl Tier for Interp<'_> {
    fn set_now(&mut self, tick: i64) {
        self.host.borrow_mut().now = tick;
        self.world.m.host.now = tick;
    }

    fn run(&mut self, entry: &str) -> Result<i64, Stop> {
        let Some(runs) = self.entries.get(entry) else {
            return Err(Stop::Broken(format!("the mod has no body `{entry}`")));
        };
        let (body, gives_int) = (runs.body.clone(), runs.gives_int);
        let out = self.call(&body, &[])?;
        self.finish()?;
        Ok(if gives_int { out[0].i64() } else { 0 })
    }

    fn resume(&mut self, now: i64) -> Result<(), Stop> {
        self.pass(now)?;
        self.finish()
    }

    fn wake(&self) -> i64 {
        let tasks = &self.world.tasks;
        if tasks.iter().any(|t| t.fresh || t.cancelled || t.every) {
            return 0;
        }
        tasks
            .iter()
            .map(|t| t.wake_at)
            .filter(|at| *at >= 0)
            .min()
            .unwrap_or(-1)
    }

    fn reload(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.host.borrow_mut().lines)
    }

    fn store(&self) -> BTreeMap<String, i64> {
        self.host.borrow().store.clone()
    }
}
