//! A function that waits, called from another mod: a paused call that spans mods,
//! on a host that carries answers between runs (`guest.tasks.signals`).
//!
//! The call goes through the host as any call between mods does ([`super::CALL`],
//! [`super::SERVE`]), its signature marked as waiting ([`super::call_signature`]).
//! The callee doesn't run the function inside the call: it starts a task of its own
//! that does (`F~begin`, [`patina_sema::waiting`]) and answers at once with the
//! **key** the result will come on ([`ANSWER_KEY`]: its unit, the task and the
//! handle, hashed, the top bit set). The caller's paused call waits on that key, as
//! a call of the mod's own waits on its task
//! ([`patina_ir::lower::task_rt::ON_SIGNAL`]).
//!
//! The callee's task runs in the callee's own runs, resumed as its other tasks are.
//! When the function returns, the task's last step (`F~waits` calling
//! `patina.waits.finish.<F>`) works the key out again from the task it is in
//! ([`CURRENT_TASK`]) and sends the result's bytes on it ([`SIGNAL`]); the host hands
//! them to the caller after that run, and the caller's paused call reads its result
//! from them ([`patina_ir::remote_answer_entry`]).
//!
//! No mod is called while it runs ([`super::Router::enter`]): the callee's task goes
//! on in runs of its own, and the answer reaches the caller in one of its own. A
//! cancelled caller leaves the callee's task running; the answer then finds no one
//! waiting for it, and the host drops it. A function that waits can't fail [A2], so
//! an answer is always a result.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::{flat, flat_result};
use patina_ir::{BinOp, Expr, Function, Inst, Local, Module, Operand, ValTy};
use patina_sema::{Ty, UnitSig};

use super::abi::{bytes_of, encode};
use super::{CALL, CallAbi};
use crate::{scan, wire};

/// `patina.generic.signal(key i64, bytes i32, len i32)`: an answer sent on `key`
/// through the host (`guest.tasks.signals.send`), its bytes as patina-wire 1 writes
/// the result.
pub const SIGNAL: &str = "patina.generic.signal";
/// `patina.generic.task.current() -> i64`: the id of the task the run is resuming,
/// 0 outside one.
pub const CURRENT_TASK: &str = "patina.generic.task.current";
/// `patina.generic.answer_key(unit i64, task i64, handle i64) -> i64`: the key a
/// waiting call's answer comes on.
pub const ANSWER_KEY: &str = "patina.generic.answer_key";

/// The prefix of a call of a dependency's function that waits.
pub(super) const REMOTE_WAIT: &str = "patina.remote_wait.";
/// The prefix of the reading of its answer.
pub(super) const REMOTE_ANSWER: &str = "patina.remote_answer.";
/// The prefix of the end of a task that answers a waiting call.
const FINISH: &str = "patina.waits.finish.";

/// FNV-1a's 64-bit prime: what [`ANSWER_KEY`] mixes with.
const FNV_PRIME: i64 = 0x0000_0100_0000_01b3;

impl CallAbi<'_> {
    /// `patina.remote_wait.<mod>::<Unit>.<fn>(handle, id, params…) -> (waiting,
    /// key, results…)`: a dependency's function that waits, through the host. The
    /// callee always answers with the key its result comes on (`waiting` 1); an
    /// answer of anything else traps, as the host answered wrong.
    pub(super) fn remote_wait_entry(&self, q: &str) -> Result<Function, String> {
        let (_, f) = self
            .foreign_fn(q)
            .ok_or_else(|| format!("the mod's code waits on `{q}`, which no dependency has"))?;
        let tys: Vec<Ty> = f.params.iter().map(|p| p.ty).collect();
        let mut params = vec![ValTy::I64, ValTy::I64];
        for t in &tys {
            params.extend(flat(*t));
        }
        let results = flat_result(f.ret, None);
        let mut all = vec![ValTy::I32, ValTy::I64];
        all.extend(results.iter().copied());
        let mut b = FnBuilder::new(patina_ir::remote_wait_entry(q), params.clone(), all);
        let args: Vec<Local> = (2..params.len()).map(|i| b.param(i)).collect();
        let handle = b.param(0);
        let (buf, len) = encode(&mut b, &tys, &args);
        let ids = (super::fnv(super::abi::unit_of(q)), super::fnv(q));
        let r = b.call_fn(
            CALL,
            vec![
                i64c(ids.0 as i64),
                i64c(ids.1 as i64),
                l(handle),
                l(buf),
                l(len),
            ],
            &[ValTy::I32; 3],
        );
        let failed = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(r[0]));
        b.if_(l(failed), |b| b.emit(Inst::Trap));
        let key = b.local(ValTy::I64);
        let p = b.set(ValTy::I32, Expr::Op(l(r[1])));
        wire::decode(&mut b, Ty::Int, &[key], &mut 0, p);
        let mut back = vec![i32c(1), l(key)];
        back.extend(results.iter().map(|t| zero(*t)));
        b.ret(back);
        Ok(b.finish())
    }

    /// `patina.remote_answer.<mod>::<Unit>.<fn>(bytes, len) -> results…`: the
    /// result the answer brought, read.
    pub(super) fn remote_answer_entry(&self, q: &str) -> Result<Function, String> {
        let (_, f) = self
            .foreign_fn(q)
            .ok_or_else(|| format!("the mod's code waits on `{q}`, which no dependency has"))?;
        let results = flat_result(f.ret, None);
        let mut b = FnBuilder::new(
            patina_ir::remote_answer_entry(q),
            vec![ValTy::I32, ValTy::I32],
            results.clone(),
        );
        let p = b.set(ValTy::I32, Expr::Op(l(b.param(0))));
        let outs: Vec<Local> = results.iter().map(|t| b.local(*t)).collect();
        wire::decode(&mut b, f.ret, &outs, &mut 0, p);
        b.ret(outs.into_iter().map(l).collect());
        Ok(b.finish())
    }

    /// In [`super::SERVE`], for another mod's call of `qualified` of unit `unit`,
    /// a function that waits: its task started (`F~begin` on the run's frames
    /// `ctx` about `handle`, with `args`), and the answer's key answered, as an
    /// `int`'s bytes. `(ok, bytes, len)`.
    pub(super) fn serve_waiting(
        &self,
        b: &mut FnBuilder,
        unit: u64,
        qualified: &str,
        handle: Local,
        call_args: Vec<Operand>,
    ) -> (Local, Local, Local) {
        let begin = patina_sema::waiting::begin_name(qualified);
        let task = b.call_fn(&begin, call_args, &[ValTy::I64])[0];
        let key = self.answer_key(b, unit, task, handle);
        let (p, n) = encode(b, &[Ty::Int], &[key]);
        let ok = b.set(ValTy::I32, Expr::Op(i32c(1)));
        (ok, p, n)
    }

    /// The key of the answer of task `task` of unit `unit`, about `handle` on a host
    /// that keeps instances (any handle's tasks are resumed on it), 0 on one of
    /// singletons, whose resume knows no other.
    pub(super) fn answer_key(
        &self,
        b: &mut FnBuilder,
        unit: u64,
        task: Local,
        handle: Local,
    ) -> Local {
        let handle = match self.by_handle {
            true => l(handle),
            false => i64c(0),
        };
        b.call_fn(
            ANSWER_KEY,
            vec![i64c(unit as i64), l(task), handle],
            &[ValTy::I64],
        )[0]
    }
}

/// What `m`'s code needs of waiting calls between mods beside the call ABI: the end
/// of each task that answers one (`patina.waits.finish.<F>`), which sends the
/// result on its key when the host carries answers (`answers`) and does nothing
/// when it doesn't (no other mod waits on it there), and [`ANSWER_KEY`], when
/// anything calls it. `by_handle` as [`CallAbi::by_handle`].
pub fn waiting_fns(
    m: &Module,
    mod_id: &str,
    units: &[UnitSig],
    answers: bool,
    by_handle: bool,
) -> Vec<Function> {
    let mut out = Vec::new();
    for q in scan::called_with_prefix(m, FINISH) {
        let Some((u, f)) = units
            .iter()
            .find_map(|u| u.fns.iter().find(|f| f.qualified == q).map(|f| (u, f)))
        else {
            continue;
        };
        let mut params = vec![ValTy::I32, ValTy::I64, ValTy::I64];
        params.extend(flat(f.ret));
        let mut b = FnBuilder::new(format!("{FINISH}{q}"), params.clone(), vec![]);
        if answers {
            let r: Vec<Local> = (3..params.len()).map(|i| b.param(i)).collect();
            let task = b.call_fn(CURRENT_TASK, vec![], &[ValTy::I64])[0];
            let handle = match by_handle {
                true => l(b.param(1)),
                false => i64c(0),
            };
            let unit = super::unit_id(mod_id, &u.name);
            let key = b.call_fn(
                ANSWER_KEY,
                vec![i64c(unit as i64), l(task), handle],
                &[ValTy::I64],
            )[0];
            let (p, n) = bytes_of(&mut b, &[f.ret], &r);
            b.call_fn(SIGNAL, vec![l(key), l(p), l(n)], &[]);
        }
        b.ret(vec![]);
        out.push(b.finish());
    }
    let calls_key = out.iter().any(|f| calls(f, ANSWER_KEY)) || scan::module_calls(m, ANSWER_KEY);
    if calls_key {
        out.push(answer_key_fn());
    }
    out
}

/// Whether `f` calls `name`.
fn calls(f: &Function, name: &str) -> bool {
    let mut found = false;
    scan::each_inst(&f.body, &mut |i| {
        if let Inst::Call {
            callee: patina_ir::Callee::Func(n),
            ..
        } = i
        {
            found |= n == name;
        }
    });
    found
}

/// [`ANSWER_KEY`]: FNV-1a's mixing of the unit, the task and the handle, the top bit
/// set, so no event's key is one ([`patina_ir::lower::task_rt::ON_SIGNAL`]).
fn answer_key_fn() -> Function {
    let mut b = FnBuilder::new(ANSWER_KEY, vec![ValTy::I64; 3], vec![ValTy::I64]);
    let k = b.set(ValTy::I64, Expr::Op(l(b.param(0))));
    for part in [b.param(1), b.param(2)] {
        let x = b.bin64(BinOp::Xor, l(k), l(part));
        let y = b.bin64(BinOp::Mul, l(x), i64c(FNV_PRIME));
        b.assign(k, Expr::Op(l(y)));
    }
    let key = b.bin64(BinOp::Or, l(k), i64c(i64::MIN));
    b.ret(vec![l(key)]);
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
