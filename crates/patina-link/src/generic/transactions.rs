//! Runs as transactions on a generic host (`guest.transactions`): every run is one,
//! and so is a call within it that can fail; the host keeps what each changed
//! until it ends, and puts it back when it is undone.
//!
//! [`Around`](super::link) calls the host's `begin` at a run's start and `end(keep)`
//! at its end, after the handlers of what it raised and before anything of the run
//! is kept. A call that can fail (a nested run, [`Inst::RunBegin`] and
//! [`Inst::RunEnd`]) is a transaction inside the run's, and so is a call another
//! mod serves: one that fails undoes only its own part. What a transaction covers
//! is the host's:
//!
//! - its ledger's cells and held values ([`super::ledger`]);
//! - **every mod a call entered within it** (`guest.mods.call`): a call into another
//!   mod is part of the caller's run (`docs/decisions.md`, Failure), so when the
//!   caller, or a call that can fail around it, fails, the callee's changes (its
//!   state, its persisted vars, what it raised for other mods and the answers it
//!   sent) are undone with it, however the callee's own run ended. The toy keeps
//!   each mod's state as it was before the first call into it within a transaction
//!   and puts it back from that.
//!
//! The outermost `end` answers false when the host refused to keep the run (its
//! ledger's run still holds a value, which it would lose): the host has undone it,
//! and the module fails the run, saying so, so the run keeps nothing. A run that traps leaves its
//! transactions open: the host undoes them.

use std::collections::BTreeMap;

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::{Callee, Function, Import, Inst, Module, Operand, ValTy};
use patina_wasm::abi::CoreSig;

/// Why a run the host refused to keep fails: it would lose a conserved value. A
/// host's interpreter says the same.
pub const HELD_AT_END: &str =
    "the run ends holding a conserved value, which it would lose: the host undid the run";
use wit_parser::Resolve;

/// The transactions' functions, by name, and the shape each must have.
const SHAPES: [(&str, &str); 2] = [
    // A run, or a call within one that can fail, starts.
    ("begin", "func()"),
    // The transaction started last ends, kept or undone: false when the host refused
    // to keep the outermost.
    ("end", "func(bool) -> bool"),
];

/// `patina.transaction.nested_end(ok)`: a nested run's end, kept when `ok` is
/// nonzero. Its answer is dropped: only the outermost can be refused.
const NESTED_END: &str = "patina.transaction.nested_end";

/// The host's transactions (`guest.transactions`), as the module imports their
/// functions, checked when the host loads.
#[derive(Clone, Debug)]
pub struct TransactionCalls {
    sigs: BTreeMap<&'static str, CoreSig>,
}

/// `guest.transactions`, checked: `begin` and `end` of the interface it names
/// (`toy:host/transactions`) in the WIT, of their shapes.
pub(super) fn transaction_calls(
    resolve: &Resolve,
    interface: &str,
    version: &str,
) -> Result<TransactionCalls, String> {
    let mut sigs = BTreeMap::new();
    for (name, shape) in SHAPES {
        let named = format!("{interface}#{name}");
        let role = format!("transactions.{name}");
        let sig = super::members::import(resolve, &role, &named, shape, version)?;
        sigs.insert(name, sig);
    }
    Ok(TransactionCalls { sigs })
}

impl TransactionCalls {
    fn callee(&self, name: &str) -> Callee {
        let s = &self.sigs[name];
        Callee::Import {
            module: s.module.clone(),
            name: s.name.clone(),
        }
    }

    /// Both imports: a module on a host of transactions imports them, since every
    /// run of it is one.
    pub(super) fn imports(&self) -> Vec<Import> {
        SHAPES.iter().map(|(n, _)| self.sigs[n].import()).collect()
    }

    /// At a run's start: its transaction begins.
    pub(super) fn begin(&self, b: &mut FnBuilder) {
        b.call(self.callee("begin"), vec![], &[]);
    }

    /// At a run's end: its transaction ends, kept when `keep` is nonzero. When the
    /// host refused to keep it, it has undone it, and the run fails here, before
    /// anything of it is kept, saying why at no statement ([`super::faults::FAIL_RUN`]).
    pub(super) fn end(&self, b: &mut FnBuilder, m: &mut Module, keep: Operand) {
        let ok = b.call(self.callee("end"), vec![keep], &[ValTy::I32])[0];
        let lost = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(ok));
        let why = m.data(HELD_AT_END.as_bytes());
        b.if_(l(lost), |b| {
            b.call_fn(
                super::faults::FAIL_RUN,
                vec![
                    patina_ir::Operand::Data(why),
                    i32c(HELD_AT_END.len() as i32),
                ],
                &[],
            );
        });
    }

    /// At the end of a run that keeps nothing (a served call that failed): its
    /// transaction undone.
    pub(super) fn undo(&self, b: &mut FnBuilder) {
        b.call(self.callee("end"), vec![i32c(0)], &[ValTy::I32]);
    }
}

/// Each nested run of `m`'s functions made a transaction inside the run's: its
/// start the host's `begin`, its end [`NESTED_END`]; then that function, when any
/// function calls it.
pub(super) fn lower(m: &mut Module, calls: &TransactionCalls) {
    let mut nested = false;
    for f in &mut m.functions {
        let body = std::mem::take(&mut f.body);
        let rewritten = crate::rewrite::rewrite(body, |i, out| {
            match i {
                Inst::RunBegin => {
                    out.push(Inst::Call {
                        callee: calls.callee("begin"),
                        args: vec![],
                        results: vec![],
                    });
                    out.push(Inst::RunBegin);
                }
                Inst::RunEnd { ok } => {
                    nested = true;
                    out.push(Inst::Call {
                        callee: Callee::Func(NESTED_END.into()),
                        args: vec![ok.clone()],
                        results: vec![],
                    });
                    out.push(Inst::RunEnd { ok });
                }
                other => out.push(other),
            }
            Ok::<(), std::convert::Infallible>(())
        });
        f.body = match rewritten {
            Ok(b) => b,
            Err(never) => match never {},
        };
    }
    if nested {
        m.functions.push(nested_end_fn(calls));
    }
}

/// [`NESTED_END`]: the host's `end`, its answer dropped.
fn nested_end_fn(calls: &TransactionCalls) -> Function {
    let mut b = FnBuilder::new(NESTED_END, vec![ValTy::I32], vec![]);
    let ok = b.param(0);
    let keep = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(ok));
    let keep = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(keep));
    b.call(calls.callee("end"), vec![l(keep)], &[ValTy::I32]);
    b.ret(vec![]);
    b.finish()
}
