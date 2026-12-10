//! Paused calls that wait for an answer another run sends (`guest.tasks.signals`):
//! a call of another mod's function that waits.
//!
//! An answer has a **key**, an `i64` with its top bit set, which no event's key has
//! ([`super::waits`] keeps an event's less its top bit). A pause that waits for one
//! lists its key as it lists an event's ([`task_rt::ON_SIGNAL`]), and its resume
//! takes the answer as it takes an event ([`task_rt::TAKE_SIGNAL`]). Which keys the
//! handle's paused calls wait for, the host is told at a run's end when the list
//! changed (`listen`), as it is told the wake; it hands an answer sent on a key
//! (`send`, [`SIGNAL`]) to each handle listening for it, after the run that sent it,
//! through the world's `deliver` export, which wakes the task as an event would
//! ([`super::DELIVER`]): due at the next resume.
//!
//! The run that sends an answer is a resume of the callee's task: the task the
//! callee's code knows it is in by [`CURRENT`].

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::task_rt;
use patina_ir::{
    BinOp, Callee, Expr, Function, GlobalId, Inst, Local, MemTy, Module, Operand, ValTy, runtime,
};

use super::{Paused, waits};
use crate::generic::calls::{CURRENT_TASK as CURRENT, SIGNAL};

/// `patina.generic.signals.listening() -> (keys i32, n i32)`: every answer's key
/// the kept tasks wait for, in the table's order.
const LISTENING: &str = "patina.generic.signals.listening";
/// `patina.generic.signals.listen(handle, keys, n)`: the host told them.
const LISTEN: &str = "patina.generic.signals.listen";

/// The task runtime's entries for answers: `on_signal` and `take_signal`
/// ([`task_rt`]), over the state block at `state`; what the pass keeps each
/// key in is the event waits' ([`waits`]).
pub(super) fn runtime(m: &mut Module, state: GlobalId) -> Vec<Function> {
    let why = m.data(b"a paused call waits for more than 16 events".to_vec());
    let mut b = FnBuilder::new(task_rt::ON_SIGNAL, vec![ValTy::I64], vec![]);
    let key = b.param(0);
    waits::push_key(&mut b, state, why, key);
    b.ret(vec![]);
    let on = b.finish();
    let mut b = FnBuilder::new(
        task_rt::TAKE_SIGNAL,
        vec![ValTy::I64],
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
    );
    let key = b.param(0);
    waits::take(&mut b, state, key);
    vec![on, b.finish()]
}

impl Paused<'_> {
    /// [`CURRENT`]: the id of the record the pass resumes (its index, plus one, in
    /// [`Paused::current`]), read where the table is now: a `start` may move it.
    pub(super) fn current_fn(&self) -> Function {
        let mut b = FnBuilder::new(CURRENT, vec![], vec![ValTy::I64]);
        let at = b.set(ValTy::I32, Expr::Op(Operand::Global(self.current)));
        let none = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(at));
        b.if_(l(none), |b| b.ret(vec![i64c(0)]));
        let i = b.bin32(BinOp::Sub, l(at), i32c(1));
        let rec = self.rec(&mut b, l(i));
        let id = b.load(MemTy::I64, l(rec), super::ID);
        b.ret(vec![l(id)]);
        b.finish()
    }

    /// [`LISTENING`]: each kept task's keys with the top bit, in turn.
    pub(super) fn listening_fn(&self) -> Function {
        let mut b = FnBuilder::new(LISTENING, vec![], vec![ValTy::I32, ValTy::I32]);
        let n = b.set(ValTy::I32, Expr::Op(i32c(0)));
        self.each_answer_key(&mut b, |b, _| {
            b.assign(n, Expr::Bin(BinOp::Add, ValTy::I32, l(n), i32c(1)));
        });
        let bytes = b.bin32(BinOp::Mul, l(n), i32c(8));
        let bytes = b.bin32(BinOp::Add, l(bytes), i32c(8));
        let keys = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
        let at = b.set(ValTy::I32, Expr::Op(l(keys)));
        self.each_answer_key(&mut b, |b, key| {
            b.store(MemTy::I64, l(at), 0, l(key));
            b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(8)));
        });
        b.ret(vec![l(keys), l(n)]);
        b.finish()
    }

    /// `body` for each key with the top bit that a kept task waits for.
    fn each_answer_key(&self, b: &mut FnBuilder, mut body: impl FnMut(&mut FnBuilder, Local)) {
        self.each_kept(b, |b, rec, _| {
            let keys = b.load(MemTy::I32, l(rec), waits::WAITS);
            let n = b.load(MemTy::I32, l(rec), waits::WAIT_N);
            let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeS, l(k), l(n));
                b.emit(Inst::BrIf(l(done), 1));
                let off = b.bin32(BinOp::Mul, l(k), i32c(8));
                let e = b.bin32(BinOp::Add, l(keys), l(off));
                let key = b.load(MemTy::I64, l(e), 0);
                let answer = b.bin64(BinOp::LtS, l(key), i64c(0));
                b.if_(l(answer), |b| body(b, key));
                b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
                b.emit(Inst::Br(0));
            });
        });
    }

    /// [`LISTEN`]: the host's `listen`, given the handle on a host of instances.
    pub(super) fn listen_fn(&self, signals: &super::SignalCalls) -> Function {
        let mut b = FnBuilder::new(LISTEN, vec![ValTy::I64, ValTy::I32, ValTy::I32], vec![]);
        let mut args = Vec::new();
        if self.by_handle {
            args.push(l(b.param(0)));
        }
        args.extend([l(b.param(1)), l(b.param(2))]);
        b.call(
            Callee::Import {
                module: signals.listen.module.clone(),
                name: signals.listen.name.clone(),
            },
            args,
            &[],
        );
        b.ret(vec![]);
        b.finish()
    }

    /// At a run's start: the keys listened for, or `n` -1 when the host must be
    /// told whatever they are (`always`, or a dropped paused call).
    pub(super) fn listening_before(&self, b: &mut FnBuilder, always: Local) -> (Local, Local) {
        let r = b.call_fn(LISTENING, vec![], &[ValTy::I32, ValTy::I32]);
        b.if_(l(always), |b| b.assign(r[1], Expr::Op(i32c(-1))));
        (r[0], r[1])
    }

    /// At a run's end: the host told the keys the handle's tasks listen for, when
    /// they are no longer `before`'s.
    pub(super) fn tell_listening(
        &self,
        b: &mut FnBuilder,
        before: (Local, Local),
        handle: &Operand,
    ) {
        let r = b.call_fn(LISTENING, vec![], &[ValTy::I32, ValTy::I32]);
        let (keys, n) = (r[0], r[1]);
        // Changed: another count, or (the same count) a key that differs.
        let changed = b.bin32(BinOp::Ne, l(n), l(before.1));
        let same_n = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(changed));
        b.if_(l(same_n), |b| {
            let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeS, l(k), l(n));
                b.emit(Inst::BrIf(l(done), 1));
                let off = b.bin32(BinOp::Mul, l(k), i32c(8));
                let mine = b.bin32(BinOp::Add, l(keys), l(off));
                let theirs = b.bin32(BinOp::Add, l(before.0), l(off));
                let a = b.load(MemTy::I64, l(mine), 0);
                let z = b.load(MemTy::I64, l(theirs), 0);
                let differs = b.bin64(BinOp::Ne, l(a), l(z));
                b.if_(l(differs), |b| b.assign(changed, Expr::Op(i32c(1))));
                b.emit(Inst::BrIf(l(differs), 1));
                b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
                b.emit(Inst::Br(0));
            });
        });
        b.if_(l(changed), |b| {
            b.call_fn(LISTEN, vec![handle.clone(), l(keys), l(n)], &[]);
        });
    }
}

/// `deliver([handle,] key, bytes, len)`'s work between a run's start and its end:
/// the answer of `key` wakes each kept task that waits for it, after any event the
/// run raised ([`super::DELIVER`] at the queue's end).
pub(in crate::generic) fn deliver(b: &mut FnBuilder, key: Local, bytes: Local, len: Local) {
    b.call_fn(
        super::DELIVER,
        vec![l(key), i32c(i32::MAX), l(bytes), l(len)],
        &[],
    );
}

/// [`SIGNAL`]: the host's `send`.
pub(in crate::generic) fn signal_fn(signals: &super::SignalCalls) -> Function {
    let mut b = FnBuilder::new(SIGNAL, vec![ValTy::I64, ValTy::I32, ValTy::I32], vec![]);
    let args = vec![l(b.param(0)), l(b.param(1)), l(b.param(2))];
    b.call(
        Callee::Import {
            module: signals.send.module.clone(),
            name: signals.send.name.clone(),
        },
        args,
        &[],
    );
    b.ret(vec![]);
    b.finish()
}
