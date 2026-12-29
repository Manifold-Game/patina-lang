//! Paused calls on a generic host: where a mod's tasks are kept between runs, and how
//! a host's `resume` runs those that are due (the proposal's "Paused calls on a
//! generic host").
//!
//! The core lowers a function that waits to a state machine that, when it pauses,
//! pushes its frames and sets a wake through the core task runtime
//! ([`crate::tasks`]). This module is what a generic host adds around it:
//!
//! - **a task table** in the run's heap: one record per task of the run's handle,
//!   decoded from each unit's saved state when the run starts ([`section`]), added
//!   to by `start` ([`patina_ir::lower::START_TASK`]) and encoded back into the unit's
//!   state when the run ends;
//! - **the pass** a `resume` export runs: every task due at the host's `now`,
//!   in the order the tasks were started, each resumed from its frames, then kept
//!   with its new frames and wake, or dropped when it ended;
//! - **the wake** the host is told: the earliest a task of the handle is due, given
//!   to the host's `wake` function whenever a run or a resume changed it.
//!
//! A task's record, [`REC`] bytes:
//!
//! | Offset | Value |
//! |---|---|
//! | 0 | its id (`i64`): the unit's [`prefix`], then the unit's count of starts |
//! | 8 | the tick it is due (`i64`), -1 for none |
//! | 16 | the unit that started it (`i32`), by index |
//! | 20 | it waits every resume (`wait until`) |
//! | 24 | it is cancelled: while calls that can fail are open, how deep they were nested when it was, so that one that fails takes it back |
//! | 28 | it has not run since it was started |
//! | 32 | its frames, outermost first, as the task runtime reads them |
//! | 36 | how many |
//! | 40 | it is still kept (0 once it ended) |
//! | 44 | it is due in this pass |
//! | 48 | what it waits for of events, and the event that woke it ([`waits`]) |
//! | 80 | its place in the order the handle's tasks were started (`i64`), which the table is in |
//!
//! A task may wait for an answer another run sends, as it waits for an event
//! ([`signals`]): a call of another mod's function that waits.

mod section;
mod signals;
mod waits;

use std::collections::BTreeMap;

use patina_host::BindingId;
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::FrameLayout;
use patina_ir::lower::{HANDLER_PREFIX, START_TASK, ctx_offset, task_rt};
use patina_ir::{
    BinOp, Callee, DataId, Expr, Function, GlobalId, Inst, Local, MemTy, Module, Operand, UnOp,
    ValTy, runtime, suspend,
};
use patina_sema::UnitSig;
use patina_wasm::abi::CoreSig;

use super::marks::Marks;
use crate::tasks::{FRAME, MAX_FRAMES, STATE_SIZE};

pub(super) use section::{DECODE, ENCODE};
pub(super) use signals::{deliver as deliver_answer, signal_fn};
pub(super) use waits::{CARRIER_KEY, DELIVER, carrier_key_fn, gone_on_fn};

/// How a host resumes paused calls, as it loaded (`guest.tasks`).
#[derive(Clone, Debug)]
pub struct TaskCalls {
    /// The world's export that resumes what is due: `resume(now)`, or
    /// `resume(handle, now)` on a host that keeps instances.
    pub resume: String,
    /// The host's function told a handle's earliest wake: `wake(at)`, or
    /// `wake(handle, at)`.
    pub wake: CoreSig,
    /// The host's ticks a second.
    pub rate: u32,
    /// The prelude member that cancels a task, which the backend answers itself.
    pub cancel: Option<BindingId>,
    /// How a paused call waits for an answer another run sends
    /// (`guest.tasks.signals`), when the host carries answers.
    pub signals: Option<SignalCalls>,
}

/// How answers reach paused calls in other runs, as the host loaded
/// (`guest.tasks.signals`; [`signals`]).
#[derive(Clone, Debug)]
pub struct SignalCalls {
    /// The host's function an answer is sent through: `send(key, payload)`.
    pub send: CoreSig,
    /// The host's function told the keys a handle's paused calls wait for:
    /// `listen(keys)`, or `listen(handle, keys)`.
    pub listen: CoreSig,
    /// The world's export an answer comes in through: `deliver(key, payload)`, or
    /// `deliver(handle, key, payload)`.
    pub deliver: String,
}

/// `patina.generic.task.cancel(task)`: the task is resumed once more, cancelled, at
/// the next resume, so its `defer`s run.
pub(super) const CANCEL: &str = "patina.generic.task.cancel";
/// `patina.generic.tasks.settle(unit, frame)`: once unit `unit`'s vars and paused
/// calls are read, its waiting timers whose tasks were not kept are let go.
pub(super) const SETTLE: &str = "patina.generic.tasks.settle";
/// `patina.generic.tasks.clear()`: an empty table, at a run's start.
pub(super) const CLEAR: &str = "patina.generic.tasks.clear";
/// `patina.generic.tasks.earliest() -> at`: the earliest a kept task is due: -1
/// for none, 0 for the next resume, else its tick.
pub(super) const EARLIEST: &str = "patina.generic.tasks.earliest";
/// `patina.generic.tasks.pass(ctx, handle, now)`: every task due at `now`, resumed.
pub(super) const PASS: &str = "patina.generic.tasks.pass";
/// `patina.generic.tasks.push() -> record`: a new record at the table's end.
const PUSH: &str = "patina.generic.tasks.push";
/// `patina.generic.tasks.place(seq) -> record`: a new record where the `seq`th task
/// started belongs in the table.
const PLACE: &str = "patina.generic.tasks.place";
/// `patina.generic.tasks.call(function, ctx, handle) -> status`: the function a
/// task's outermost frame names, resumed; 3 when the mod has no such function.
const CALL: &str = "patina.generic.tasks.call";
/// `patina.generic.tasks.known(function, site, layout) -> i32`: whether a frame is
/// at one of the mod's wait sites.
const KNOWN: &str = "patina.generic.tasks.known";
/// `patina.generic.tasks.wake(handle, at)`: the host told.
const WAKE: &str = "patina.generic.tasks.wake";
/// `patina.generic.tasks.run_begin()`: a nested run begins, the table's length kept.
const RUN_BEGIN: &str = "patina.generic.tasks.run_begin";
/// `patina.generic.tasks.run_end(ok)`: when the nested run failed, the tasks it
/// started are dropped, and each unit's count of starts put back.
const RUN_END: &str = "patina.generic.tasks.run_end";

/// A task record's fields ([`REC`] bytes; the module docs' table).
const ID: u32 = 0;
const AT: u32 = 8;
const UNIT: u32 = 16;
const EVERY: u32 = 20;
const CANCELLED: u32 = 24;
const FRESH: u32 = 28;
const FRAMES: u32 = 32;
const COUNT: u32 = 36;
const KEPT: u32 = 40;
const DUE: u32 = 44;
/// Where its order of starting is: past [`waits`]' fields.
const SEQ: u32 = 80;
/// A task record's size: the fields above, [`waits`]' among them.
const REC: i32 = 88;

/// What a run is told when its calls that wait are nested past the most.
const TOO_DEEP: &[u8] = b"calls that wait are nested too deep (at most 32)";

/// A function that waits, which a task's outermost frame may name.
struct Resumable {
    id: u32,
    name: String,
    /// Its flat parameters past the handler's prefix and before the mode: zeros on
    /// a resume, which reads its values from its frame.
    zeros: Vec<ValTy>,
    results: Vec<ValTy>,
}

/// A mod's paused calls on a generic host: what its code that waits needs, and
/// where its task table is.
pub(super) struct Paused<'a> {
    calls: &'a TaskCalls,
    by_handle: bool,
    units: usize,
    resumables: Vec<Resumable>,
    /// Every wait site of the mod: (function, site, layout).
    sites: Vec<(u32, u32, u64)>,
    /// Each waiting timer's task function, with its unit and the offset of the
    /// hidden var that keeps its task (T5).
    timers: Vec<(u32, usize, u32)>,
    /// Each unit's [`prefix`], eight bytes apiece.
    prefixes: DataId,
    /// The table's address, its length and its room, in records.
    table: GlobalId,
    len: GlobalId,
    room: GlobalId,
    /// Each unit's count of starts, eight bytes apiece.
    counts: GlobalId,
    /// The table's length at each open nested run's begin: a task started inside a
    /// call that can fail joins its transaction ([`super::marks`]).
    nested: Marks,
    /// Whether a call that can fail, not ended yet, cancelled a task.
    undoable: GlobalId,
    /// Whether reading the run's state dropped a paused call (its code moved, or its
    /// bytes were wrong): the host's wake is then stale, and is told again.
    dropped: GlobalId,
    /// The task runtime's state block, while a task runs.
    pub(super) state: GlobalId,
    /// The event queue's length, in a mod whose code waits for an event
    /// ([`waits`]): `None` in one that waits for none, whose tasks hear nothing.
    events: Option<GlobalId>,
    /// How the host carries answers, in a mod whose code waits for one
    /// ([`signals`]).
    answers: Option<&'a SignalCalls>,
    /// The table index of the task being resumed, plus one; 0 outside one
    /// ([`crate::generic::calls::CURRENT_TASK`]).
    current: GlobalId,
    /// The events the mod's code waits for on another carrier, by key ([`waits`]):
    /// none unless the host keeps instances and carries answers.
    pub(in crate::generic) carrier_keys: Vec<i64>,
    /// The dependencies' events the mod's code waits for, by key ([`waits`]): none
    /// unless the host carries events between mods and answers.
    pub(in crate::generic) mod_keys: Vec<i64>,
    /// Whether the host sends a carrier's gone notice to the calls waiting on its
    /// events (`guest.instances.gone`): a resume that notice made finds the
    /// carrier gone ([`again`]).
    pub(in crate::generic) gone: bool,
}

/// What a run's start knew, for its end to tell the host what changed: the
/// earliest wake, and the keys of the answers the handle's tasks wait for.
pub(super) struct Before {
    at: Local,
    listening: Option<(Local, Local)>,
}

/// The high half of the ids of unit `name`'s tasks: its name hashed (FNV-1a, 31
/// bits), so ids differ between the units of a handle and outlive a build.
pub fn prefix(name: &str) -> i64 {
    let h = patina_host::fnv1a(name.as_bytes(), patina_host::FNV_OFFSET) as u32 & 0x7fff_ffff;
    i64::from(h) << 32
}

/// Each of `names`' [`prefix`], no two alike: of names that hash alike, the first in
/// the order of the alphabet has its hash and each later one the next number free.
pub fn prefixes(names: &[&str]) -> Vec<i64> {
    let mut sorted: Vec<&str> = names.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut taken: BTreeMap<i64, &str> = BTreeMap::new();
    for name in sorted {
        let mut p = prefix(name);
        while taken.contains_key(&p) {
            p = (p + (1 << 32)) & i64::MAX;
        }
        taken.insert(p, name);
    }
    let of: BTreeMap<&str, i64> = taken.into_iter().map(|(p, n)| (n, p)).collect();
    names.iter().map(|n| of[n]).collect()
}

impl<'a> Paused<'a> {
    /// The paused calls of a mod whose bodies are `bodies`: `None` when none of its
    /// code waits. A mod whose code waits on a host that resumes nothing is refused.
    /// `events` is the event queue's length when its code waits for an event or
    /// for an answer; `answers`, whether it waits for an answer.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn of(
        m: &mut Module,
        calls: Option<&'a TaskCalls>,
        by_handle: bool,
        units: &[UnitSig],
        layouts: &[FrameLayout],
        bodies: &[&patina_ir::lower::Lowered],
        events: Option<GlobalId>,
        answers: bool,
    ) -> Result<Option<Paused<'a>>, String> {
        let waiting: Vec<_> = bodies.iter().filter(|b| !b.sites_wait.is_empty()).collect();
        let Some(first) = waiting.first() else {
            return Ok(None);
        };
        let calls = calls.ok_or_else(|| {
            format!(
                "`{}` waits, and this host resumes no paused calls: its `host.json` names no `guest.tasks`",
                first.function.name
            )
        })?;
        let resumables = waiting
            .iter()
            .map(|b| {
                let f = &b.function;
                Resumable {
                    id: suspend::function_id(&f.name),
                    name: f.name.clone(),
                    zeros: f.params[HANDLER_PREFIX.len()..f.params.len() - 1].to_vec(),
                    results: f.results.clone(),
                }
            })
            .collect();
        let sites = waiting
            .iter()
            .flat_map(|b| b.sites_wait.iter())
            .map(|s| (s.function, s.site, s.layout))
            .collect();
        let mut timers = Vec::new();
        for (ci, (c, layout)) in units.iter().zip(layouts).enumerate() {
            for h in c.handlers.iter().filter(|h| h.every.is_some()) {
                let body = patina_sema::timer_body_name(&h.qualified);
                let var = patina_sema::timer_task_var(&h.qualified);
                if let (true, Some(vi)) = (
                    c.fns.iter().any(|f| f.qualified == body),
                    c.vars.iter().position(|v| v.name == var),
                ) {
                    timers.push((suspend::function_id(&body), ci, layout.var(vi).offset));
                }
            }
        }
        let answers = match (answers, calls.signals.as_ref()) {
            (false, _) => None,
            (true, Some(s)) => Some(s),
            (true, None) => {
                return Err(
                    "the mod's code waits for another mod's call, and this host carries no answer \
                     between runs: its `host.json` names no `guest.tasks.signals`"
                        .into(),
                );
            }
        };
        let names: Vec<&str> = units.iter().map(|u| u.name.as_str()).collect();
        let prefixes = m.data(
            prefixes(&names)
                .into_iter()
                .flat_map(i64::to_le_bytes)
                .collect::<Vec<u8>>(),
        );
        Ok(Some(Paused {
            calls,
            by_handle,
            units: units.len(),
            resumables,
            sites,
            timers,
            prefixes,
            table: m.global(0),
            len: m.global(0),
            room: m.global(0),
            counts: m.global(0),
            nested: Marks::new(m),
            undoable: m.global(0),
            dropped: m.global(0),
            state: m.global(0),
            events,
            answers,
            current: m.global(0),
            carrier_keys: Vec::new(),
            mod_keys: Vec::new(),
            gone: false,
        }))
    }

    /// Every function the mod's paused calls need: the core task runtime over the
    /// state block, `start`, cancel, the table, the pass, and the host's `wake`.
    pub(super) fn functions(&self, m: &mut Module) -> Vec<Function> {
        let mut out = crate::tasks::task_runtime(
            m,
            &crate::tasks::TaskRuntime {
                state: self.state,
                held: None,
                too_deep: TOO_DEEP,
                watches: false,
                events_at: self.events.map(|_| waits::S_EVENTS),
            },
        );
        out.extend(crate::tasks::race_runtime(self.state));
        if self.events.is_some() {
            let keys = waits::Across {
                carriers: &self.carrier_keys,
                mods: &self.mod_keys,
                by_handle: self.by_handle,
            };
            out.extend(waits::runtime(m, self.state, &keys));
            out.push(waits::deliver(self));
        }
        if let Some(signals) = self.answers {
            out.extend(signals::runtime(m, self.state));
            out.push(self.listening_fn());
            out.push(self.listen_fn(signals));
        }
        out.push(self.current_fn());
        out.extend([
            self.clear(),
            self.push(),
            self.place(),
            self.nested.begin_fn(RUN_BEGIN, self.len),
            self.run_end(),
            self.start_task(),
            self.cancel(),
            again(self.gone.then_some(self.state)),
            self.known(),
            self.call(),
            self.earliest(),
            self.pass(),
            self.wake(),
            section::decode(self),
            section::encode(self),
            self.settle(),
        ]);
        out
    }

    /// Whether the mod's code waits for an answer another run sends: the host is
    /// told the keys it listens for, and hands it answers ([`signals`]).
    pub(super) fn listens(&self) -> bool {
        self.answers.is_some()
    }

    /// The host's imports this module calls: its `wake`, and its `listen` in a mod
    /// that waits for answers.
    pub(super) fn imports(&self) -> Vec<patina_ir::Import> {
        let mut out = vec![self.calls.wake.import()];
        out.extend(self.answers.map(|s| s.listen.import()));
        out
    }

    /// At a run's end: the host told the handle's earliest wake, when it is no
    /// longer `before` (what it was when the run's tasks were loaded).
    /// The wake to compare the run's end with, once its state is read: the
    /// earliest, or -2 (never a wake, so the end tells the host whatever it is)
    /// when the host must hear it (`always`, after a load) or reading the state
    /// dropped a paused call the host was told of.
    /// In a mod that waits for answers, the keys it listens for likewise.
    pub(super) fn before(&self, b: &mut FnBuilder, always: bool) -> Before {
        let at = match always {
            true => b.set(ValTy::I64, Expr::Op(i64c(-2))),
            false => b.call_fn(EARLIEST, vec![], &[ValTy::I64])[0],
        };
        let dropped = b.bin32(BinOp::Ne, Operand::Global(self.dropped), i32c(0));
        b.if_(l(dropped), |b| b.assign(at, Expr::Op(i64c(-2))));
        let listening = self.answers.map(|_| {
            let force = b.bin64(BinOp::Eq, l(at), i64c(-2));
            self.listening_before(b, force)
        });
        Before { at, listening }
    }

    /// At a run's end: the host told what changed since `before`.
    pub(super) fn tell(&self, b: &mut FnBuilder, before: Before, handle: &Operand) {
        let after = b.call_fn(EARLIEST, vec![], &[ValTy::I64])[0];
        let changed = b.bin64(BinOp::Ne, l(before.at), l(after));
        b.if_(l(changed), |b| {
            b.call_fn(WAKE, vec![handle.clone(), l(after)], &[]);
        });
        if let Some(listening) = before.listening {
            self.tell_listening(b, listening, handle);
        }
    }

    /// The address of record `i` (an `i32`).
    fn rec(&self, b: &mut FnBuilder, i: Operand) -> Local {
        let off = b.bin32(BinOp::Mul, i, i32c(REC));
        b.bin32(BinOp::Add, Operand::Global(self.table), l(off))
    }

    /// Each kept record of the table, as it is at the loop's start: `body` given
    /// the record's address and its index.
    fn each_kept(&self, b: &mut FnBuilder, mut body: impl FnMut(&mut FnBuilder, Local, Local)) {
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let n = b.set(ValTy::I32, Expr::Op(Operand::Global(self.len)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let rec = self.rec(b, l(i));
            let kept = b.load(MemTy::I32, l(rec), KEPT);
            b.if_(l(kept), |b| body(b, rec, i));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
    }

    /// [`CLEAR`]: no tasks, and each unit's count of starts at 0 until its state is
    /// read.
    fn clear(&self) -> Function {
        let mut b = FnBuilder::new(CLEAR, vec![], vec![]);
        for g in [self.table, self.len, self.room, self.dropped, self.undoable] {
            b.emit(Inst::SetGlobal(g, i32c(0)));
        }
        let size = (self.units.max(1) * 8) as i32;
        let counts = b.call_fn(runtime::ALLOC, vec![i32c(size), i32c(8)], &[ValTy::I32])[0];
        for u in 0..self.units {
            b.store(MemTy::I64, l(counts), (u * 8) as u32, i64c(0));
        }
        b.emit(Inst::SetGlobal(self.counts, l(counts)));
        self.nested.clear(&mut b);
        b.ret(vec![]);
        b.finish()
    }

    /// A nested run's begin or end, rewritten into what marks the table: a call of
    /// [`RUN_BEGIN`] or [`RUN_END`]. Anything else is pushed as it is.
    pub(in crate::generic) fn nested(&self, i: &Inst, out: &mut Vec<Inst>) {
        let (name, args) = match i {
            Inst::RunBegin => (RUN_BEGIN, vec![]),
            Inst::RunEnd { ok } => (RUN_END, vec![ok.clone()]),
            _ => return,
        };
        out.push(Inst::Call {
            callee: Callee::Func(name.into()),
            args,
            results: vec![],
        });
    }

    /// [`RUN_END`]: when the nested run failed, each task it started dropped (the
    /// records past its begin's mark) and its unit's count of starts taken back, so
    /// the next start is given the id it would have had; and each task it cancelled
    /// cancelled no more. One that kept what it did hands its cancels to the run around
    /// it.
    fn run_end(&self) -> Function {
        let ended = |b: &mut FnBuilder, ok: Local| {
            b.if_(Operand::Global(self.undoable), |b| {
                let around = b.bin32(BinOp::Add, self.nested.depth(), i32c(1));
                self.each_kept(b, |b, rec, _| {
                    let at = b.load(MemTy::I32, l(rec), CANCELLED);
                    let its = b.bin32(BinOp::GtS, l(at), l(around));
                    b.if_(l(its), |b| {
                        let now = b.set(ValTy::I32, Expr::Op(i32c(0)));
                        b.if_(l(ok), |b| b.assign(now, Expr::Op(l(around))));
                        b.store(MemTy::I32, l(rec), CANCELLED, l(now));
                    });
                });
                let outermost = b.un(UnOp::Eqz, ValTy::I32, self.nested.depth());
                b.if_(l(outermost), |b| {
                    b.emit(Inst::SetGlobal(self.undoable, i32c(0)));
                });
            });
        };
        self.nested.end_fn(RUN_END, self.len, ended, |b, mark| {
            let i = b.set(ValTy::I32, Expr::Op(l(mark)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeS, l(i), Operand::Global(self.len));
                b.emit(Inst::BrIf(l(done), 1));
                let rec = self.rec(b, l(i));
                let unit = b.load(MemTy::I32, l(rec), UNIT);
                let at = b.bin32(BinOp::Mul, l(unit), i32c(8));
                let count = b.bin32(BinOp::Add, Operand::Global(self.counts), l(at));
                let n = b.load(MemTy::I64, l(count), 0);
                let n = b.bin64(BinOp::Sub, l(n), i64c(1));
                b.store(MemTy::I64, l(count), 0, l(n));
                b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
                b.emit(Inst::Br(0));
            });
        })
    }

    /// [`PUSH`]: a record at the table's end, the table moved to twice the room
    /// when it is full.
    fn push(&self) -> Function {
        let mut b = FnBuilder::new(PUSH, vec![], vec![ValTy::I32]);
        let (len, room) = (Operand::Global(self.len), Operand::Global(self.room));
        let full = b.bin32(BinOp::GeS, len.clone(), room.clone());
        b.if_(l(full), |b| {
            let twice = b.bin32(BinOp::Mul, room.clone(), i32c(2));
            let none = b.bin32(BinOp::Eq, room.clone(), i32c(0));
            b.if_(l(none), |b| b.assign(twice, Expr::Op(i32c(8))));
            let bytes = b.bin32(BinOp::Mul, l(twice), i32c(REC));
            let moved = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
            let used = b.bin32(BinOp::Mul, len.clone(), i32c(REC));
            b.emit(Inst::Copy {
                dst: l(moved),
                src: Operand::Global(self.table),
                len: l(used),
            });
            b.emit(Inst::SetGlobal(self.table, l(moved)));
            b.emit(Inst::SetGlobal(self.room, l(twice)));
        });
        let rec = self.rec(&mut b, len.clone());
        let next = b.bin32(BinOp::Add, len, i32c(1));
        b.emit(Inst::SetGlobal(self.len, l(next)));
        b.ret(vec![l(rec)]);
        b.finish()
    }

    /// [`PLACE`]: the record at the table's end, read from its unit's state with its
    /// order of starting `seq`, moved up to its place in that order. Each unit keeps
    /// its own tasks, so the table is put together unit by unit.
    fn place(&self) -> Function {
        let mut b = FnBuilder::new(PLACE, vec![ValTy::I64], vec![ValTy::I32]);
        let seq = b.param(0);
        b.call_fn(PUSH, vec![], &[ValTy::I32]);
        let i = b.bin32(BinOp::Sub, Operand::Global(self.len), i32c(1));
        b.loop_(|b| {
            let first = b.bin32(BinOp::LeS, l(i), i32c(0));
            b.emit(Inst::BrIf(l(first), 1));
            let above = b.bin32(BinOp::Sub, l(i), i32c(1));
            let above = self.rec(b, l(above));
            let its = b.load(MemTy::I64, l(above), SEQ);
            let placed = b.bin64(BinOp::LeS, l(its), l(seq));
            b.emit(Inst::BrIf(l(placed), 1));
            let here = self.rec(b, l(i));
            b.emit(Inst::Copy {
                dst: l(here),
                src: l(above),
                len: i32c(REC),
            });
            b.assign(i, Expr::Bin(BinOp::Sub, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        let rec = self.rec(&mut b, l(i));
        b.store(MemTy::I64, l(rec), SEQ, l(seq));
        b.ret(vec![l(rec)]);
        b.finish()
    }

    /// Fill a new record (from [`PUSH`] or [`PLACE`]) with a kept task's fields.
    #[allow(clippy::too_many_arguments)]
    fn fill(
        b: &mut FnBuilder,
        rec: Local,
        id: Operand,
        at: Operand,
        unit: Operand,
        flags: [Operand; 3],
        frames: Operand,
        count: Operand,
    ) {
        b.store(MemTy::I64, l(rec), ID, id);
        b.store(MemTy::I64, l(rec), AT, at);
        b.store(MemTy::I32, l(rec), UNIT, unit);
        let [every, cancelled, fresh] = flags;
        b.store(MemTy::I32, l(rec), EVERY, every);
        b.store(MemTy::I32, l(rec), CANCELLED, cancelled);
        b.store(MemTy::I32, l(rec), FRESH, fresh);
        b.store(MemTy::I32, l(rec), FRAMES, frames);
        b.store(MemTy::I32, l(rec), COUNT, count);
        b.store(MemTy::I32, l(rec), KEPT, i32c(1));
        b.store(MemTy::I32, l(rec), DUE, i32c(0));
        waits::fill(b, rec);
    }

    /// `start f(…)` ([`START_TASK`]): `spawn(unit, owner, function, site, layout, locals,
    /// len) -> task`, a task of the unit's whose one frame is the function's start,
    /// due at the next resume. Its id is the unit's prefix and its next count.
    fn start_task(&self) -> Function {
        let mut b = FnBuilder::new(
            START_TASK,
            vec![
                ValTy::I32,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
            ],
            vec![ValTy::I64],
        );
        let unit = b.param(0);
        let at = b.bin32(BinOp::Mul, l(unit), i32c(8));
        let count = b.bin32(BinOp::Add, Operand::Global(self.counts), l(at));
        let n = b.load(MemTy::I64, l(count), 0);
        let n = b.bin64(BinOp::Add, l(n), i64c(1));
        b.store(MemTy::I64, l(count), 0, l(n));
        let p = b.bin32(BinOp::Add, Operand::Data(self.prefixes), l(at));
        let prefix = b.load(MemTy::I64, l(p), 0);
        let id = b.bin64(BinOp::Or, l(prefix), l(n));
        let frame = b.call_fn(runtime::ALLOC, vec![i32c(FRAME), i32c(8)], &[ValTy::I32])[0];
        b.store(MemTy::I32, l(frame), 0, l(b.param(2)));
        b.store(MemTy::I32, l(frame), 4, l(b.param(3)));
        b.store(MemTy::I64, l(frame), 8, l(b.param(4)));
        b.store(MemTy::I32, l(frame), 16, l(b.param(5)));
        b.store(MemTy::I32, l(frame), 20, l(b.param(6)));
        // Started after every task of the table, which is in the order of starting.
        let seq = b.set(ValTy::I64, Expr::Op(i64c(1)));
        let some = b.bin32(BinOp::GtS, Operand::Global(self.len), i32c(0));
        b.if_(l(some), |b| {
            let last = b.bin32(BinOp::Sub, Operand::Global(self.len), i32c(1));
            let last = self.rec(b, l(last));
            let its = b.load(MemTy::I64, l(last), SEQ);
            b.assign(seq, Expr::Bin(BinOp::Add, ValTy::I64, l(its), i64c(1)));
        });
        let rec = b.call_fn(PUSH, vec![], &[ValTy::I32])[0];
        b.store(MemTy::I64, l(rec), SEQ, l(seq));
        Self::fill(
            &mut b,
            rec,
            l(id),
            i64c(-1),
            l(unit),
            [i32c(0), i32c(0), i32c(1)],
            l(frame),
            i32c(1),
        );
        b.ret(vec![l(id)]);
        b.finish()
    }

    /// [`CANCEL`]: the kept task of that id marked cancelled, by the depth it is
    /// cancelled at ([`Paused::run_end`]); none, or one cancelled already, nothing.
    fn cancel(&self) -> Function {
        let mut b = FnBuilder::new(CANCEL, vec![ValTy::I64], vec![]);
        let id = b.param(0);
        self.each_kept(&mut b, |b, rec, _| {
            let its = b.load(MemTy::I64, l(rec), ID);
            let is = b.bin64(BinOp::Eq, l(its), l(id));
            let cancelled = b.load(MemTy::I32, l(rec), CANCELLED);
            let not_yet = b.un(UnOp::Eqz, ValTy::I32, l(cancelled));
            let marks = b.bin32(BinOp::And, l(is), l(not_yet));
            b.if_(l(marks), |b| {
                let depth = b.bin32(BinOp::Add, self.nested.depth(), i32c(1));
                b.store(MemTy::I32, l(rec), CANCELLED, l(depth));
                b.if_(self.nested.depth(), |b| {
                    b.emit(Inst::SetGlobal(self.undoable, i32c(1)));
                });
            });
        });
        b.ret(vec![]);
        b.finish()
    }

    /// [`SETTLE`]: each waiting timer of the unit whose task is not kept let go: the
    /// build reading the unit's state dropped it, so nothing will end it, and the timer
    /// runs again (T5).
    fn settle(&self) -> Function {
        let mut b = FnBuilder::new(SETTLE, vec![ValTy::I32, ValTy::I32], vec![]);
        let (unit, frame) = (b.param(0), b.param(1));
        for (_, its, offset) in &self.timers {
            let is = b.bin32(BinOp::Eq, l(unit), i32c(*its as i32));
            b.if_(l(is), |b| {
                let task = b.load(MemTy::I64, l(frame), *offset);
                let found = b.set(ValTy::I32, Expr::Op(i32c(0)));
                self.each_kept(b, |b, rec, _| {
                    let id = b.load(MemTy::I64, l(rec), ID);
                    let same = b.bin64(BinOp::Eq, l(id), l(task));
                    b.assign(found, Expr::Bin(BinOp::Or, ValTy::I32, l(found), l(same)));
                });
                let gone = b.un(UnOp::Eqz, ValTy::I32, l(found));
                b.if_(l(gone), |b| b.store(MemTy::I64, l(frame), *offset, i64c(0)));
            });
        }
        b.ret(vec![]);
        b.finish()
    }

    /// [`KNOWN`]: whether a frame is at one of the mod's wait sites, its layout the
    /// same: a frame saved by another build resumes only where this one has its
    /// site (M4).
    fn known(&self) -> Function {
        let mut b = FnBuilder::new(
            KNOWN,
            vec![ValTy::I32, ValTy::I32, ValTy::I64],
            vec![ValTy::I32],
        );
        for (f, site, layout) in &self.sites {
            let a = b.bin32(BinOp::Eq, l(b.param(0)), i32c(*f as i32));
            let s = b.bin32(BinOp::Eq, l(b.param(1)), i32c(*site as i32));
            let y = b.bin64(BinOp::Eq, l(b.param(2)), i64c(*layout as i64));
            let both = b.bin32(BinOp::And, l(a), l(s));
            let all = b.bin32(BinOp::And, l(both), l(y));
            b.if_(l(all), |b| b.ret(vec![i32c(1)]));
        }
        b.ret(vec![i32c(0)]);
        b.finish()
    }

    /// [`CALL`]: the function a task's outermost frame names, resumed (mode 1, its
    /// parameters zeros: it reads its values from its frame), about the handle.
    fn call(&self) -> Function {
        let mut b = FnBuilder::new(
            CALL,
            vec![ValTy::I32, ValTy::I32, ValTy::I64],
            vec![ValTy::I32],
        );
        let (f, ctx, handle) = (b.param(0), b.param(1), b.param(2));
        for r in &self.resumables {
            let is = b.bin32(BinOp::Eq, l(f), i32c(r.id as i32));
            b.if_(l(is), |b| {
                let mut args = vec![l(ctx), l(handle), l(handle)];
                args.extend(r.zeros.iter().map(|t| zero(*t)));
                args.push(i32c(1));
                let out = b.call_fn(&r.name, args, &r.results);
                b.ret(vec![l(out[0])]);
            });
        }
        b.ret(vec![i32c(3)]);
        b.finish()
    }

    /// [`EARLIEST`]: over the kept tasks, 0 for one due at the next resume (just
    /// started, cancelled, or waiting every resume), else the least tick one is due;
    /// -1 when none waits.
    fn earliest(&self) -> Function {
        let mut b = FnBuilder::new(EARLIEST, vec![], vec![ValTy::I64]);
        let best = b.set(ValTy::I64, Expr::Op(i64c(-1)));
        self.each_kept(&mut b, |b, rec, _| {
            let at = b.load(MemTy::I64, l(rec), AT);
            let soon = Self::soon(b, rec);
            b.if_(l(soon), |b| b.assign(at, Expr::Op(i64c(0))));
            let some = b.bin64(BinOp::GeS, l(at), i64c(0));
            let none = b.bin64(BinOp::LtS, l(best), i64c(0));
            let less = b.bin64(BinOp::LtS, l(at), l(best));
            let better = b.bin32(BinOp::Or, l(none), l(less));
            let take = b.bin32(BinOp::And, l(some), l(better));
            b.if_(l(take), |b| b.assign(best, Expr::Op(l(at))));
        });
        b.ret(vec![l(best)]);
        b.finish()
    }

    /// Whether the task at `rec` is due at any resume: just started, cancelled,
    /// waiting every resume (`wait until`, which polls its condition at each), or
    /// woken by an event it waits for ([`waits`]).
    fn soon(b: &mut FnBuilder, rec: Local) -> Local {
        let fresh = b.load(MemTy::I32, l(rec), FRESH);
        let cancelled = b.load(MemTy::I32, l(rec), CANCELLED);
        let every = b.load(MemTy::I32, l(rec), EVERY);
        let a = b.bin32(BinOp::Or, l(fresh), l(cancelled));
        let a = b.bin32(BinOp::Or, l(a), l(every));
        let woken = waits::woken(b, rec);
        b.bin32(BinOp::Or, l(a), l(woken))
    }

    /// [`PASS`]: the tasks due at `now`, chosen before any runs (one started or
    /// cancelled in the pass waits for the next), each resumed in the order they
    /// were started. One that pauses again keeps its new frames, outermost first,
    /// and its wake; one that ended is dropped, and a waiting timer's hidden var
    /// let go (T5).
    fn pass(&self) -> Function {
        let mut b = FnBuilder::new(PASS, vec![ValTy::I32, ValTy::I64, ValTy::I64], vec![]);
        let (ctx, handle, now) = (b.param(0), b.param(1), b.param(2));
        self.each_kept(&mut b, |b, rec, _| {
            let at = b.load(MemTy::I64, l(rec), AT);
            let some = b.bin64(BinOp::GeS, l(at), i64c(0));
            let come = b.bin64(BinOp::GeS, l(now), l(at));
            let timed = b.bin32(BinOp::And, l(some), l(come));
            let soon = Self::soon(b, rec);
            let due = b.bin32(BinOp::Or, l(timed), l(soon));
            b.store(MemTy::I32, l(rec), DUE, l(due));
        });
        self.each_kept(&mut b, |b, rec, i| {
            let due = b.load(MemTy::I32, l(rec), DUE);
            b.if_(l(due), |b| self.resume_one(b, rec, i, ctx, handle, now));
        });
        b.ret(vec![]);
        b.finish()
    }

    /// One due task resumed: the state block made for its frames, its outermost
    /// function called, and the task kept or dropped.
    fn resume_one(
        &self,
        b: &mut FnBuilder,
        rec: Local,
        i: Local,
        ctx: Local,
        handle: Local,
        now: Local,
    ) {
        let frames = b.load(MemTy::I32, l(rec), FRAMES);
        let count = b.load(MemTy::I32, l(rec), COUNT);
        let outer = b.load(MemTy::I32, l(frames), 0);
        let size = match self.events {
            Some(_) => waits::STATE_WITH_EVENTS,
            None => STATE_SIZE,
        };
        let s = b.call_fn(runtime::ALLOC, vec![i32c(size), i32c(8)], &[ValTy::I32])[0];
        let pushed = b.call_fn(
            runtime::ALLOC,
            vec![i32c(FRAME * MAX_FRAMES), i32c(8)],
            &[ValTy::I32],
        )[0];
        let cancelled = b.load(MemTy::I32, l(rec), CANCELLED);
        b.store(MemTy::I32, l(s), 0, l(frames));
        b.store(MemTy::I32, l(s), 4, l(count));
        b.store(MemTy::I32, l(s), 8, i32c(0));
        b.store(MemTy::I32, l(s), 12, l(pushed));
        b.store(MemTy::I32, l(s), 16, i32c(0));
        b.store(MemTy::I32, l(s), 20, l(cancelled));
        b.store(MemTy::I32, l(s), 24, i32c(0));
        b.store(MemTy::I64, l(s), 32, i64c(-1));
        b.store(MemTy::I64, l(s), 40, l(now));
        b.store(MemTy::I32, l(s), 48, i32c(self.calls.rate as i32));
        if self.events.is_some() {
            waits::begin(b, rec, s);
        }
        b.emit(Inst::SetGlobal(self.state, l(s)));
        let one_more = b.bin32(BinOp::Add, l(i), i32c(1));
        b.emit(Inst::SetGlobal(self.current, l(one_more)));
        let status = b.call_fn(CALL, vec![l(outer), l(ctx), l(handle)], &[ValTy::I32])[0];
        b.emit(Inst::SetGlobal(self.current, i32c(0)));
        // A `start` in the call may have moved the table.
        let rec = self.rec(b, l(i));
        let paused = b.bin32(BinOp::Eq, l(status), i32c(1));
        b.if_else(
            l(paused),
            |b| {
                // Pushed innermost first; kept outermost first.
                let k = b.load(MemTy::I32, l(s), 16);
                let bytes = b.bin32(BinOp::Mul, l(k), i32c(FRAME));
                let kept = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
                let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
                b.loop_(|b| {
                    let done = b.bin32(BinOp::GeS, l(j), l(k));
                    b.emit(Inst::BrIf(l(done), 1));
                    let from = b.bin32(BinOp::Sub, l(k), i32c(1));
                    let from = b.bin32(BinOp::Sub, l(from), l(j));
                    let off = b.bin32(BinOp::Mul, l(from), i32c(FRAME));
                    let src = b.bin32(BinOp::Add, l(pushed), l(off));
                    let off = b.bin32(BinOp::Mul, l(j), i32c(FRAME));
                    let dst = b.bin32(BinOp::Add, l(kept), l(off));
                    b.emit(Inst::Copy {
                        dst: l(dst),
                        src: l(src),
                        len: i32c(FRAME),
                    });
                    b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
                    b.emit(Inst::Br(0));
                });
                b.store(MemTy::I32, l(rec), FRAMES, l(kept));
                b.store(MemTy::I32, l(rec), COUNT, l(k));
                let at = b.load(MemTy::I64, l(s), 32);
                b.store(MemTy::I64, l(rec), AT, l(at));
                let every = b.load(MemTy::I32, l(s), 24);
                b.store(MemTy::I32, l(rec), EVERY, l(every));
                b.store(MemTy::I32, l(rec), FRESH, i32c(0));
                if let Some(len) = self.events {
                    waits::kept(b, rec, s, len);
                }
            },
            |b| {
                b.store(MemTy::I32, l(rec), KEPT, i32c(0));
                for (f, unit, offset) in &self.timers {
                    let is = b.bin32(BinOp::Eq, l(outer), i32c(*f as i32));
                    b.if_(l(is), |b| {
                        let frame = b.load(MemTy::I32, l(ctx), ctx_offset(*unit as u16));
                        b.store(MemTy::I64, l(frame), *offset, i64c(0));
                    });
                }
            },
        );
    }

    /// [`WAKE`]: the host's `wake`, given the handle on a host of instances.
    fn wake(&self) -> Function {
        let mut b = FnBuilder::new(WAKE, vec![ValTy::I64, ValTy::I64], vec![]);
        let mut args = Vec::new();
        if self.by_handle {
            args.push(l(b.param(0)));
        }
        args.push(l(b.param(1)));
        b.call(
            Callee::Import {
                module: self.calls.wake.module.clone(),
                name: self.calls.wake.name.clone(),
            },
            args,
            &[],
        );
        b.ret(vec![]);
        b.finish()
    }
}

/// `patina.task.again(id) -> handle`: the entity a paused call kept, found again.
/// A generic host's handles are their own lasting ids, so it is the id; on a host
/// that sends gone notices (`gone`, the state block), [`task_rt::GONE`] when this
/// resume came of the carrier's ([`waits::came_of_gone`]).
fn again(gone: Option<GlobalId>) -> Function {
    let mut b = FnBuilder::new(task_rt::AGAIN, vec![ValTy::I64], vec![ValTy::I64]);
    if let Some(state) = gone {
        let handle = b.param(0);
        let is = waits::came_of_gone(&mut b, state, handle);
        b.if_(l(is), |b| b.ret(vec![i64c(task_rt::GONE)]));
    }
    b.ret(vec![l(b.param(0))]);
    b.finish()
}

/// A flat value's zero.
fn zero(t: ValTy) -> Operand {
    match t {
        ValTy::I32 => i32c(0),
        ValTy::I64 => i64c(0),
        ValTy::F64 => Operand::F64(0),
        ValTy::F32 => Operand::F32(0),
    }
}
