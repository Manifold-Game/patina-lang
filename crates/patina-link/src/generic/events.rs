//! Events on a generic host: what `emit` raises is heard after the run that raised
//! it, as the language says (D4), by the handlers of every unit that hears it.
//!
//! On a host of singletons an event's hearers are every handler of its event in
//! the mod (its own unit's `on bumped`, another's `on counter.bumped`); on a host
//! of instances, those of the units the run's handle carries. An `emit` appends a record to a queue in the module's memory:
//! the event's number, then each value it carries, eight bytes each. When the run's
//! body is done, the entry export hears the queue from its start: each record's
//! handlers run in the order the mod declares them, and what they raise joins the
//! queue's end, so events are heard in the order they were raised. A run that
//! faults traps, so it raises nothing; a nested run that fails (a call that can
//! fail, which failed) drops what it raised: its begin keeps the queue's length on
//! a stack, and its end, when it failed, cuts the queue back to it (A2).

use std::collections::BTreeMap;

use patina_backend::BodyRef;
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::Lowered;
use patina_ir::lower::flat;
use patina_ir::{
    BinOp, Callee, Function, GlobalId, Inst, Local, MemTy, Module, Operand, ValTy, runtime,
};
use patina_sema::UnitSig;

/// One event the mod's code raises.
pub(super) struct Raised {
    /// Its number in the queue's records.
    id: i64,
    /// The values it carries, flat.
    flat: Vec<ValTy>,
    /// The function each handler of it was lowered as, in the mod's order, with
    /// how many of the event's values it takes and its unit.
    heard_by: Vec<(String, usize, usize)>,
}

/// The mod's events, and where their queue is.
pub(super) struct Events {
    /// By the unit that declares it and its name.
    raised: BTreeMap<(String, String), Raised>,
    /// The queue's records, how many bytes they take, and how many it has room for.
    queue: GlobalId,
    len: GlobalId,
    cap: GlobalId,
    /// The queue's length at each open nested run's begin: where, how many bytes,
    /// and room for how many.
    marks: GlobalId,
    depth: GlobalId,
    room: GlobalId,
}

/// A nested run's begin: keeps the queue's length.
const RUN_BEGIN: &str = "patina.generic.run_begin";
/// A nested run's end, `(ok)`: when it failed, the queue is cut back to its begin.
const RUN_END: &str = "patina.generic.run_end";

/// The function an `emit` of `unit`'s `event` becomes: it adds the event's record.
fn emit_name(unit: &str, event: &str) -> String {
    format!("patina.generic.emit.{unit}.{event}")
}

/// One slot of a record.
const SLOT: u32 = 8;

fn mem(t: ValTy) -> MemTy {
    match t {
        ValTy::I32 => MemTy::I32,
        ValTy::I64 => MemTy::I64,
        // An `f32` is never a value a body carries.
        ValTy::F64 | ValTy::F32 => MemTy::F64,
    }
}

impl Events {
    /// Every event the mod's units declare, each with the handlers of `bodies`
    /// that hear it.
    pub(super) fn of(
        m: &mut Module,
        units: &[UnitSig],
        bodies: &[(usize, BodyRef, &Lowered)],
    ) -> Events {
        let mut raised = BTreeMap::new();
        for c in units {
            for e in &c.events {
                let flat: Vec<ValTy> = e.params.iter().flat_map(|(_, t)| flat(*t)).collect();
                let id = raised.len() as i64;
                raised.insert(
                    (c.name.clone(), e.name.clone()),
                    Raised {
                        id,
                        flat,
                        heard_by: Vec::new(),
                    },
                );
            }
        }
        // Each handler of an event, in the mod's order: its unit's, then its own.
        let mut hearers = Vec::new();
        for (ci, body, lowered) in bodies {
            let BodyRef::Handler(hi) = body else { continue };
            let Some(event) = units[*ci].handlers.get(*hi).and_then(|h| h.script.clone()) else {
                continue;
            };
            hearers.push((*ci, *hi, event, &lowered.function));
        }
        hearers.sort_by_key(|(ci, hi, _, _)| (*ci, *hi));
        for (ci, _, event, f) in hearers {
            let Some(heard) = raised.get_mut(&event) else {
                continue;
            };
            let takes = f
                .params
                .len()
                .saturating_sub(patina_ir::lower::HANDLER_PREFIX.len());
            heard
                .heard_by
                .push((f.name.clone(), takes.min(heard.flat.len()), ci));
        }
        Events {
            raised,
            queue: m.global(0),
            len: m.global(0),
            cap: m.global(0),
            marks: m.global(0),
            depth: m.global(0),
            room: m.global(0),
        }
    }

    /// Whether anything raises or hears an event: when nothing does, a nested
    /// run's begin and end have nothing to mark.
    fn any(&self) -> bool {
        !self.raised.is_empty()
    }

    /// A nested run's begin or end, rewritten into what marks the queue: a call of
    /// [`RUN_BEGIN`] or [`RUN_END`], or nothing when the mod has no events.
    pub(super) fn nested(&self, i: Inst, out: &mut Vec<Inst>) {
        if !self.any() {
            return;
        }
        let (name, args) = match i {
            Inst::RunBegin => (RUN_BEGIN, vec![]),
            Inst::RunEnd { ok } => (RUN_END, vec![ok]),
            other => {
                out.push(other);
                return;
            }
        };
        out.push(Inst::Call {
            callee: Callee::Func(name.into()),
            args,
            results: vec![],
        });
    }

    /// The functions [`Events::nested`] calls, when the mod has events.
    pub(super) fn nested_fns(&self) -> Vec<Function> {
        if !self.any() {
            return Vec::new();
        }
        let mut b = FnBuilder::new(RUN_BEGIN, vec![], vec![]);
        let need = b.bin32(BinOp::Add, Operand::Global(self.depth), i32c(4));
        let full = b.bin32(BinOp::GtS, l(need), Operand::Global(self.room));
        b.if_(l(full), |b| {
            let twice = b.bin32(BinOp::Mul, Operand::Global(self.room), i32c(2));
            let room = b.bin32(BinOp::Add, l(twice), i32c(64));
            let p = b.call_fn(runtime::ALLOC, vec![l(room), i32c(4)], &[ValTy::I32])[0];
            b.emit(Inst::Copy {
                dst: l(p),
                src: Operand::Global(self.marks),
                len: Operand::Global(self.depth),
            });
            b.emit(Inst::SetGlobal(self.marks, l(p)));
            b.emit(Inst::SetGlobal(self.room, l(room)));
        });
        let at = b.bin32(
            BinOp::Add,
            Operand::Global(self.marks),
            Operand::Global(self.depth),
        );
        b.store(MemTy::I32, l(at), 0, Operand::Global(self.len));
        b.emit(Inst::SetGlobal(self.depth, l(need)));
        let begin = b.finish();

        let mut b = FnBuilder::new(RUN_END, vec![ValTy::I32], vec![]);
        let ok = b.param(0);
        let depth = b.bin32(BinOp::Sub, Operand::Global(self.depth), i32c(4));
        b.emit(Inst::SetGlobal(self.depth, l(depth)));
        let failed = b.bin32(BinOp::Eq, l(ok), i32c(0));
        b.if_(l(failed), |b| {
            let at = b.bin32(BinOp::Add, Operand::Global(self.marks), l(depth));
            let len = b.load(MemTy::I32, l(at), 0);
            b.emit(Inst::SetGlobal(self.len, l(len)));
        });
        vec![begin, b.finish()]
    }

    /// An `emit`, rewritten into a call of the function that queues its record.
    pub(super) fn emit(&self, unit: &str, event: &str, args: Vec<Operand>) -> Inst {
        Inst::Call {
            callee: Callee::Func(emit_name(unit, event)),
            args,
            results: vec![],
        }
    }

    /// The functions [`Events::emit`] calls: one for each event, which adds its
    /// record to the queue, making room when it is full.
    pub(super) fn emit_fns(&self) -> Vec<Function> {
        let mut out = Vec::new();
        for ((unit, event), r) in &self.raised {
            let mut b = FnBuilder::new(emit_name(unit, event), r.flat.clone(), vec![]);
            let size = SLOT as i32 * (1 + r.flat.len() as i32);
            let need = b.bin32(BinOp::Add, Operand::Global(self.len), i32c(size));
            let full = b.bin32(BinOp::GtS, l(need), Operand::Global(self.cap));
            b.if_(l(full), |b| {
                let twice = b.bin32(BinOp::Mul, Operand::Global(self.cap), i32c(2));
                let cap = b.bin32(BinOp::Add, l(twice), i32c(size * 8));
                let p = b.call_fn(runtime::ALLOC, vec![l(cap), i32c(8)], &[ValTy::I32])[0];
                b.emit(Inst::Copy {
                    dst: l(p),
                    src: Operand::Global(self.queue),
                    len: Operand::Global(self.len),
                });
                b.emit(Inst::SetGlobal(self.queue, l(p)));
                b.emit(Inst::SetGlobal(self.cap, l(cap)));
            });
            let at = b.bin32(
                BinOp::Add,
                Operand::Global(self.queue),
                Operand::Global(self.len),
            );
            b.store(MemTy::I64, l(at), 0, i64c(r.id));
            for (k, t) in r.flat.iter().enumerate() {
                let v = l(b.param(k));
                b.store(mem(*t), l(at), SLOT * (k as u32 + 1), v);
            }
            b.emit(Inst::SetGlobal(self.len, l(need)));
            out.push(b.finish());
        }
        out
    }

    /// At a run's start: an empty queue, with no memory yet. What an earlier run
    /// left (its memory was reset, or it trapped) is gone.
    pub(super) fn clear(&self, b: &mut FnBuilder) {
        for g in [
            self.queue, self.len, self.cap, self.marks, self.depth, self.room,
        ] {
            b.emit(Inst::SetGlobal(g, i32c(0)));
        }
    }

    /// In the entry export, after the body: hear the queue's records in order, each
    /// by its handlers with the unit frames `ctx`, run for `handle`, until none is
    /// left; then empty it. `carried`, for a host of instances, says which units
    /// the handle carries: only theirs hear.
    pub(super) fn hear_all(
        &self,
        b: &mut FnBuilder,
        ctx: Operand,
        handle: &Operand,
        carried: Option<&BTreeMap<usize, Local>>,
    ) {
        if self.raised.values().all(|r| r.heard_by.is_empty()) {
            // Raised or not, nothing hears them.
            b.emit(Inst::SetGlobal(self.len, i32c(0)));
            return;
        }
        let i = b.local(ValTy::I32);
        b.assign(i, patina_ir::Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), Operand::Global(self.len));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Add, Operand::Global(self.queue), l(i));
            let id = b.load(MemTy::I64, l(at), 0);
            for r in self.raised.values() {
                let is = b.bin64(BinOp::Eq, l(id), i64c(r.id));
                b.if_(l(is), |b| {
                    let vals: Vec<Operand> = r
                        .flat
                        .iter()
                        .enumerate()
                        .map(|(k, t)| l(b.load(mem(*t), l(at), SLOT * (k as u32 + 1))))
                        .collect();
                    for (f, takes, ci) in &r.heard_by {
                        let mut args = vec![ctx.clone(), handle.clone(), handle.clone()];
                        args.extend(vals[..*takes].iter().cloned());
                        match carried {
                            None => {
                                b.call_fn(f, args, &[]);
                            }
                            Some(carried) => {
                                if let Some(k) = carried.get(ci) {
                                    b.if_(l(*k), |b| {
                                        b.call_fn(f, args, &[]);
                                    });
                                }
                            }
                        }
                    }
                    let size = SLOT as i32 * (1 + r.flat.len() as i32);
                    b.assign(
                        i,
                        patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(size)),
                    );
                    b.emit(Inst::Br(1));
                });
            }
            // A record of no event: the queue was written past.
            b.emit(Inst::Trap);
        });
        b.emit(Inst::SetGlobal(self.len, i32c(0)));
    }
}
