//! `on every` on the engine's entity timers [T5].
//!
//! The engine keeps when each timer of each entity runs next (`manifold:core/timers`),
//! saved with the entity. A mod declares its timers (`ScriptDecls.entity_timers`:
//! an id, the component, a name) and one server system that runs them
//! (`timer_system`), which the engine calls on a tick with a timer of the mod due
//! and not otherwise. That system here is `patina.sys.timers`:
//!
//! - It takes the due timers (`take-due`, rows of 32 bytes) and, for each, calls
//!   the function of that timer ([`timer_name`]), which loads the entity's frames,
//!   runs the timer's function (the one sema made of the handler,
//!   `<Component>.every <interval>#run`) and writes back what it changed.
//! - The timer's function reads the interval first, once, with the component's
//!   settings and vars in reach, and asks whether its code runs
//!   (`entity.timer_runs(interval)`, [`RUNS`]), which keeps the interval as whole
//!   ticks. After the function the system hands that to the engine (`ran`), which
//!   runs the timer next that many ticks on. Code that changes its own interval
//!   is felt at the next run.
//! - A timer the engine is only starting (its entity is new, or the timer is: the
//!   row's `starting` flag) runs no code: its interval is read and answered, and
//!   the engine puts the first run at a point in the interval that is the entity's
//!   own.
//! - An interval that is no time above zero runs no code either: it is said (a
//!   warning, where the interval is written) and answered one second, so the timer
//!   looks again then. A rate of zero means never.
//! - A run that fails is the engine's to deal with: the whole run is undone, the
//!   first timer handed and not answered is blamed and set one interval on, and
//!   the system is called again for the rest.
//!
//! **At one of the tick's limits** (the searches a mod may make in a tick, the
//! entities it may read) the timers stop and the system returns: the timer that
//! met the limit and the ones after it are not answered, so they are due next
//! tick, and nothing failed. For that a timer whose code can meet such a limit
//! runs in a nested run of its own, which is rolled back when it did; the search
//! or read that was refused answers nothing found ([`Glue::tick_limit`]) and the
//! code runs on to its end, for nothing. A timer whose code searches and reads
//! nothing has no nested run: it costs what its code costs.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{
    BinOp, Callee, Expr, Function, GlobalId, Inst, MemTy, Module, Operand, SrcPos, UnOp, ValTy,
};
use wit_parser::Type;

use crate::glue::{Frame, Glue};
use patina_link::tasks::{Round, ticks};

/// The declared system that runs the mod's due timers.
pub const SYSTEM_TIMERS: &str = "patina_timers";
pub const SYS_FN: &str = "patina.sys.timers";
/// `patina.timer.runs(seconds) -> bool`: a timer's interval, read before its code,
/// and whether the code runs.
pub const RUNS: &str = "patina.timer.runs";
/// `patina.timer.bad(site)`: an interval that is no time above zero is said.
pub const BAD: &str = "patina.timer.bad";
/// `on start`'s question to its timer [D5]: whether this is the starting row.
pub const STARTS: &str = "patina.timer.starts";
/// The most due timers asked for in one run: the engine hands no more.
const MOST: i32 = 4096;
/// A due timer's row: the entity's handle, its lasting id, the component's type
/// id, the timer's id, flags (bit 0: starting).
const ROW: i32 = 32;
/// A search wider than this is refused for its width, not for the tick's limits
/// (the engine's `MAX_QUERY_RADIUS`, in metres).
const WIDEST: f64 = 256.0;
/// The engine's code for a refusal at one of the tick's limits
/// (`other("tick-limit")`, `tick_limit_refused`).
const TICK_LIMIT: &str = "tick-limit";
/// What is said of an interval that is no time above zero.
pub const NO_INTERVAL: &str = "`every` needs a time above zero between runs, and this is not one now (is a rate zero?). The timer looks again in a second.";

/// What the timer system and a timer's code share, in globals.
#[derive(Clone, Copy, Debug)]
pub struct TimerState {
    /// Whether the timer in hand is only being started (its code does not run).
    pub starting: GlobalId,
    /// The interval the timer's function read, in ticks; 0 for none said, and
    /// below zero for one that is no time above zero.
    pub interval: GlobalId,
    /// Ticks a second, read once a run of the system.
    pub rate: GlobalId,
    /// 1 while a timer's code runs in a nested run of its own.
    pub nested: GlobalId,
    /// Set when that code met one of the tick's limits.
    pub limit: GlobalId,
}

impl TimerState {
    pub fn new(m: &mut Module) -> Self {
        TimerState {
            starting: m.global(0),
            interval: m.global(0),
            rate: m.global(0),
            nested: m.global(0),
            limit: m.global(0),
        }
    }
}

/// One `on every` of one component.
pub struct Timer {
    pub component: usize,
    /// The id the engine knows it by: from its name, so the timer keeps its time
    /// across a reload while its interval is written the same.
    pub id: u32,
    /// `Tower.every 1 / fire_rate`: what a problem and a cost row call it.
    pub name: String,
    /// The function its code became.
    pub run: String,
    /// The components a run reaches: its own first.
    pub reach: Vec<usize>,
    pub decl: Option<SrcPos>,
    /// Where its interval is written.
    pub at: Option<SrcPos>,
    /// Whether its code can meet one of the tick's limits.
    pub limited: bool,
    /// `on start`'s timer [D5]: a missing need leaves it starting, asked again next
    /// tick, so the start waits for what it needs.
    pub starts: bool,
}

/// A timer's id: the low 32 bits of its name's hash.
pub fn timer_id(name: &str) -> u32 {
    crate::decls::type_id(name) as u32
}

pub fn timer_name(component: &str, id: u32) -> String {
    format!("patina.timer.{component}.{id}")
}

impl Glue<'_> {
    fn timers_if(&self) -> String {
        format!("manifold:core/timers@{}", self.resolved.version)
    }

    /// [`RUNS`].
    pub fn timer_runs_fn(&self) -> Result<Function, String> {
        let st = self.timers.ok_or("a timer's interval with no timer")?;
        let mut b = FnBuilder::new(RUNS, vec![ValTy::F64], vec![ValTy::I32]);
        let seconds = b.param(0);
        // No time above zero (zero, less, not a number), or longer than any
        // world lasts: no code runs, and the timer's function says so after.
        let above = b.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::GtS,
                ValTy::F64,
                l(seconds),
                Operand::F64(0f64.to_bits()),
            ),
        );
        let below = b.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::LtS,
                ValTy::F64,
                l(seconds),
                Operand::F64(1e9f64.to_bits()),
            ),
        );
        let fine = b.bin32(BinOp::And, l(above), l(below));
        let bad = b.un(UnOp::Eqz, ValTy::I32, l(fine));
        b.if_(l(bad), |b| {
            b.emit(Inst::SetGlobal(st.interval, i32c(-1)));
            b.ret(vec![i32c(0)]);
        });
        let t = ticks(
            &mut b,
            l(seconds),
            Operand::Global(st.rate),
            Round::Nearest,
            1,
            i64::from(i32::MAX),
        );
        let t = b.un(UnOp::Wrap, ValTy::I64, l(t));
        b.emit(Inst::SetGlobal(st.interval, l(t)));
        // A timer the engine is only starting has its interval, and runs nothing.
        let starting = b.set(ValTy::I32, Expr::Op(Operand::Global(st.starting)));
        let runs = b.un(UnOp::Eqz, ValTy::I32, l(starting));
        b.ret(vec![l(runs)]);
        Ok(b.finish())
    }

    /// [`STARTS`]: on the engine's starting row, `on start`'s code runs; on any
    /// row the timer is answered the longest interval the engine keeps, so it
    /// comes back long after any world has stopped and runs nothing then.
    pub fn timer_starts_fn(&self) -> Result<Function, String> {
        let st = self.timers.ok_or("`on start` with no timer")?;
        let mut b = FnBuilder::new(STARTS, vec![], vec![ValTy::I32]);
        b.emit(Inst::SetGlobal(st.interval, i32c(i32::MAX)));
        let starting = b.set(ValTy::I32, Expr::Op(Operand::Global(st.starting)));
        b.ret(vec![l(starting)]);
        Ok(b.finish())
    }

    /// [`BAD`]: the words for an interval that is no time above zero, where the
    /// interval is written, and one second for the interval.
    pub fn timer_bad_fn(&self, m: &mut Module) -> Result<Function, String> {
        let st = self.timers.ok_or("a timer's interval with no timer")?;
        let diag = format!("manifold:core/diagnostics@{}", self.resolved.version);
        let (log, sig) = self.import(m, &diag, "log")?;
        let level = self.types.param_of(&diag, "log", "level")?;
        let warn = self.types.case(&level, "warn")?;
        let at = self.types.param_of(&diag, "log", "at")?;
        let mapped = self.types.case(&at, "mapped")?;
        let text = m.data(NO_INTERVAL.as_bytes().to_vec());
        let mut b = FnBuilder::new(BAD, vec![ValTy::I32], vec![]);
        // (level, message, at: mapped(site)): the site's number is the first of
        // the variant's flat values, and any after it are nothing.
        let mut args = vec![
            i32c(warn as i32),
            Operand::Data(text),
            i32c(NO_INTERVAL.len() as i32),
            i32c(mapped as i32),
        ];
        let first = args.len();
        for (k, t) in sig.params.iter().enumerate().skip(first) {
            args.push(match (k == first, t) {
                (true, ValTy::I64) => l(b.un(UnOp::ExtendU, ValTy::I32, l(b.param(0)))),
                (true, _) => l(b.param(0)),
                (false, ValTy::I64) => i64c(0),
                (false, _) => i32c(0),
            });
        }
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: log,
            args,
            results: vec![],
        });
        let rate = b.set(ValTy::I32, Expr::Op(Operand::Global(st.rate)));
        b.emit(Inst::SetGlobal(st.interval, l(rate)));
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`timer_name`]`(bundle, entity, id)`: one due timer of one entity. It
    /// leaves the interval in ticks ([`TimerState::interval`]), or the limit
    /// flag set and nothing changed.
    pub fn timer_fn(
        &self,
        m: &mut Module,
        t: &Timer,
        frames: &[Frame<'_>],
    ) -> Result<Function, String> {
        let st = self.timers.ok_or("a timer with no timer state")?;
        let journal = format!("manifold:core/journal@{}", self.resolved.version);
        let name = timer_name(&frames[t.component].component.name, t.id);
        let mut b = FnBuilder::new(name, vec![ValTy::I32, ValTy::I64, ValTy::I64], vec![]);
        let (handle, entity, id) = (b.param(0), b.param(1), b.param(2));
        // The engine hands a timer only for an entity that carries its component.
        // Something that component needs is missing: nothing runs, and the timer
        // looks again in a second. `on start`'s is left unanswered, so it stays
        // starting and is asked again next tick.
        for &c in t.reach.iter().skip(1) {
            let present = self.carries(&mut b, frames, c, l(handle), l(entity));
            let absent = b.un(UnOp::Eqz, ValTy::I32, l(present));
            let starts = t.starts;
            b.if_(l(absent), |b| {
                if !starts {
                    let rate = b.set(ValTy::I32, Expr::Op(Operand::Global(st.rate)));
                    b.emit(Inst::SetGlobal(st.interval, l(rate)));
                }
                b.ret(vec![]);
            });
        }
        let nested = if t.limited {
            let (begin, _) = self.import(m, &journal, "begin")?;
            let (commit, _) = self.import(m, &journal, "commit")?;
            let (rollback, _) = self.import(m, &journal, "rollback")?;
            b.call(begin, vec![], &[ValTy::I32]);
            b.emit(Inst::SetGlobal(st.nested, i32c(1)));
            Some((commit, rollback))
        } else {
            None
        };
        let ctx = self.open_frames(&mut b, frames, &t.reach, l(handle), l(entity));
        b.call_fn(&t.run, vec![l(ctx), l(entity), l(id)], &[]);
        if let Some((_, rollback)) = &nested {
            b.emit(Inst::SetGlobal(st.nested, i32c(0)));
            // One of the tick's limits was met: what the code did is undone, and
            // the timer is left as it was, due.
            let met = b.set(ValTy::I32, Expr::Op(Operand::Global(st.limit)));
            b.if_(l(met), |b| {
                b.call(rollback.clone(), vec![], &[ValTy::I32]);
                b.ret(vec![]);
            });
        }
        Self::flush_frames(&mut b, ctx);
        if let Some((commit, _)) = nested {
            b.call(commit, vec![], &[ValTy::I32]);
        }
        let said = b.set(ValTy::I32, Expr::Op(Operand::Global(st.interval)));
        let bad = b.bin32(BinOp::LtS, l(said), i32c(0));
        let site = t.at.or(t.decl).map_or(0, |p| m.site(p));
        b.if_(l(bad), |b| {
            b.call_fn(BAD, vec![i32c(site as i32)], &[]);
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`SYS_FN`]`(bundle)`: the mod's due timers, each run and answered.
    pub fn timer_system(
        &self,
        m: &mut Module,
        timers: &[Timer],
        frames: &[Frame<'_>],
    ) -> Result<Function, String> {
        let st = self.timers.ok_or("a timer system with no timer state")?;
        let iface = self.timers_if();
        let time = format!("manifold:world/world-time@{}", self.resolved.version);
        let (take, take_sig) = self
            .import(m, &iface, "take-due")
            .map_err(|e| format!("this engine has no entity timers for `on every`: {e}"))?;
        let (ran, ran_sig) = self.import(m, &iface, "ran")?;
        let (rate, _) = self.import(m, &time, "tick-rate")?;

        let mut b = FnBuilder::new(SYS_FN, vec![ValTy::I32], vec![]);
        let handle = b.param(0);
        b.emit(Inst::SetGlobal(self.bundle_global, l(handle)));
        b.emit(Inst::SetGlobal(st.limit, i32c(0)));
        b.emit(Inst::SetGlobal(st.nested, i32c(0)));
        // The entity ops the apply pass refused are logged by whichever of the
        // mod's systems runs.
        if self.logs_refusals {
            b.call_fn(crate::glue_ext::LOG_REFUSALS, vec![], &[]);
        }
        let r = b.call(rate, vec![], &[ValTy::I32])[0];
        b.emit(Inst::SetGlobal(st.rate, l(r)));
        let out = Self::alloc(&mut b, 8, 4);
        let args = vec![i32c(MOST), l(out)];
        self.checked(&take_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: take,
            args,
            results: vec![],
        });
        let at = b.load(MemTy::I32, l(out), 0);
        let bytes = b.load(MemTy::I32, l(out), 4);
        let end = b.bin32(BinOp::Add, l(at), l(bytes));
        let mut failure: Result<(), String> = Ok(());
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeU, l(at), l(end));
            b.emit(Inst::BrIf(l(done), 1));
            let entity = b.load(MemTy::I64, l(at), 0);
            let id = b.load(MemTy::I64, l(at), 8);
            let component = b.load(MemTy::I64, l(at), 16);
            let timer = b.load(MemTy::I32, l(at), 24);
            let flags = b.load(MemTy::I32, l(at), 28);
            let starting = b.bin32(BinOp::And, l(flags), i32c(1));
            b.emit(Inst::SetGlobal(st.starting, l(starting)));
            b.emit(Inst::SetGlobal(st.interval, i32c(0)));
            // Which timer: ids are the mod's own, one for each.
            b.block_(|b| {
                for t in timers {
                    let is = b.bin32(BinOp::Eq, l(timer), i32c(t.id as i32));
                    b.if_(l(is), |b| {
                        b.call_fn(
                            &timer_name(&frames[t.component].component.name, t.id),
                            vec![l(handle), l(entity), l(id)],
                            &[],
                        );
                        b.emit(Inst::Br(1));
                    });
                }
            });
            // One of the tick's limits: this timer and the ones after it are
            // left unanswered, and are due next tick.
            let met = b.set(ValTy::I32, Expr::Op(Operand::Global(st.limit)));
            b.emit(Inst::BrIf(l(met), 1));
            // Answered: it runs next that many ticks on. (A timer this code
            // does not know is left alone; the engine hands none.)
            let interval = b.set(ValTy::I32, Expr::Op(Operand::Global(st.interval)));
            b.if_(l(interval), |b| {
                let args = vec![l(entity), l(component), l(timer), l(interval), i64c(0)];
                if let Err(e) = self.checked(&ran_sig, &args, b) {
                    failure = Err(e);
                }
                b.call(ran.clone(), args, &[ValTy::I32]);
            });
            b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(ROW)));
            b.emit(Inst::Br(0));
        });
        failure?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// At an entry of the mod that is no timer's: no timer's code is running. (A
    /// timer's run that trapped left the mark set; a refusal for size in a
    /// handler must fail its run, as it always did.) Nothing in a mod with no
    /// timer.
    pub(crate) fn no_timer_runs(&self, b: &mut FnBuilder) {
        if let Some(st) = self.timers {
            b.emit(Inst::SetGlobal(st.nested, i32c(0)));
        }
    }

    /// After a search or a read of entities whose answer is at `rp`, in a mod
    /// with timers: when the engine refused it at one of the tick's limits while
    /// a timer's code runs in its nested run, the limit is noted and `nothing` is
    /// the answer. The timer's function then undoes the run and the timers stop
    /// for the tick ([`Self::timer_fn`]). Anywhere else the refusal fails the run,
    /// as it did.
    ///
    /// Which refusal is a tick's limit: on an engine that says so
    /// (`tick_limit_refused`, final list D01), `other("tick-limit")`, and a
    /// `too-large` is the call's own limit, which fails the run (the timer would
    /// meet it again on every tick). Before that engine, `too-large`, when
    /// `within` allows that to be a tick's limit and not a region too wide.
    pub(crate) fn tick_limit(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        ret: &Type,
        rp: patina_ir::Local,
        within: Option<(Operand, Operand)>,
        nothing: Vec<Operand>,
    ) -> Result<(), String> {
        let Some(st) = self.timers else {
            return Ok(());
        };
        let (po, _, err) = self.types.result_payload(ret)?;
        let Some(err) = err else {
            return Ok(());
        };
        if self.resolved.tick_limit_refused {
            let Some(other) = self
                .types
                .cases(&err)
                .unwrap_or_default()
                .iter()
                .position(|(name, _)| name == "other")
            else {
                return Ok(());
            };
            let words_at = po + self.types.variant_payload(&err)?;
            let (code, code_len) = Self::text(m, TICK_LIMIT);
            let failed = b.load(MemTy::U8, l(rp), 0);
            b.if_(l(failed), |b| {
                let case = b.load(MemTy::U8, l(rp), po);
                let is = b.bin32(BinOp::Eq, l(case), i32c(other as i32));
                let nested = b.set(ValTy::I32, Expr::Op(Operand::Global(st.nested)));
                let maybe = b.bin32(BinOp::And, l(is), l(nested));
                b.if_(l(maybe), |b| {
                    let at = b.load(MemTy::I32, l(rp), words_at);
                    let len = b.load(MemTy::I32, l(rp), words_at + 4);
                    let limit = b.call_fn(
                        patina_ir::runtime::STR_EQ,
                        vec![l(at), l(len), code, code_len],
                        &[ValTy::I32],
                    )[0];
                    b.if_(l(limit), |b| {
                        b.emit(Inst::SetGlobal(st.limit, i32c(1)));
                        b.ret(nothing);
                    });
                });
            });
            return Ok(());
        }
        let Some(too_large) = self
            .types
            .cases(&err)
            .unwrap_or_default()
            .iter()
            .position(|(name, _)| name == "too-large")
        else {
            return Ok(());
        };
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| {
            let case = b.load(MemTy::U8, l(rp), po);
            let is = b.bin32(BinOp::Eq, l(case), i32c(too_large as i32));
            let nested = b.set(ValTy::I32, Expr::Op(Operand::Global(st.nested)));
            let mut limit = b.bin32(BinOp::And, l(is), l(nested));
            if let Some((has_region, radius)) = within {
                // A search of a region wider than the engine searches is refused
                // for that, with the same word.
                let narrow = b.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::LeS,
                        ValTy::F64,
                        radius,
                        Operand::F64(WIDEST.to_bits()),
                    ),
                );
                let everywhere = b.un(UnOp::Eqz, ValTy::I32, has_region);
                let fits = b.bin32(BinOp::Or, l(narrow), l(everywhere));
                limit = b.bin32(BinOp::And, l(limit), l(fits));
            }
            b.if_(l(limit), |b| {
                b.emit(Inst::SetGlobal(st.limit, i32c(1)));
                b.ret(nothing);
            });
        });
        Ok(())
    }
}

/// Whether the function `start`, or anything it calls, calls one of `targets`:
/// by name, over the module's functions. A call to a function that is not in the
/// module yet counts as one, but for the runtime's own.
pub fn reaches(m: &Module, start: &str, targets: &[&str]) -> bool {
    let mut seen: Vec<&str> = vec![start];
    let mut k = 0;
    while k < seen.len() {
        let Some(f) = m.function(seen[k]) else {
            // The host backend's own (a search, a read) is asked by name;
            // anything else not there yet is not known to be harmless.
            if targets.contains(&seen[k]) || !seen[k].starts_with("patina.rt.") {
                return true;
            }
            k += 1;
            continue;
        };
        if targets.contains(&seen[k]) {
            return true;
        }
        let mut found: Vec<&str> = Vec::new();
        patina_link::scan::each_inst(&f.body, &mut |i| {
            if let Inst::Call {
                callee: Callee::Func(name),
                ..
            } = i
            {
                found.push(name.as_str())
            }
        });
        for name in found {
            if !seen.contains(&name) {
                seen.push(name);
            }
        }
        k += 1;
    }
    false
}
