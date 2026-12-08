//! Conserved amounts on a generic host (`guest.ledger`): the host's ledger keeps
//! them, by cell, and every run is a transaction of it.
//!
//! The lowering leaves each op on a conserved value as an [`Inst::Conserved`]
//! (`Mint`, `Take`, `Put`, `ValueOf`, `Split`, `Merge`, `Burn`, `HeldValue` and the
//! `…At` forms). Here each becomes a call of the ledger's WIT interface, which
//! `host.json`'s `guest.ledger` names (`toy:host/ledger`):
//!
//! - a **cell** is where an amount a var keeps is: its unit's name and the var's
//!   (`Bank.vault`), or, for a map's entry, the var's and the key's
//!   (`Bank.boxes/7`; `Bank.boxes/7/coins` when the entry's struct keeps more than
//!   one). It is the mod's own: a host running several mods keeps each one's cells
//!   apart. Each op names the handle the run is about too (0 on a host of
//!   singletons);
//! - a **held** value is an amount a run holds, out of any cell: a handle the host
//!   gives (from 1), which lives for one run, and crosses into another mod's call as
//!   it is (the call ABI writes it as a number);
//! - a **run is a transaction**: [`Around`](super::link) calls `begin` at its start
//!   and `end(keep)` at its end, after the handlers of what it raised. A call that can
//!   fail (a nested run, [`Inst::RunBegin`] and [`Inst::RunEnd`]) is a transaction
//!   inside it, and so is a call another mod serves: one that fails undoes only its
//!   own part. The outermost `end` answers false when the run still holds a value
//!   (it would be lost): the host undoes the whole run, and the module traps, so the
//!   run keeps nothing. A run that traps leaves its transaction open: the host
//!   undoes it.
//!
//! The ledger keeps what the language conserves. An amount is made only by `mint`
//! and ended only by `burn`; `split`, `merge`, `take` and `put` move it. A unique
//! struct of plain values needs no cell: the checker alone keeps it from being
//! copied, and its fields are kept in the module's bytes as a struct's are
//! ([`patina_sema::limits::kept_between_runs`]). An amount a unique struct keeps in a
//! map's entry is in the entry's cell, as the lowering puts it there.
//!
//! The generic backend never answers a take `busy`: a data-only host's runs don't
//! overlap, so a cell is held by no other run.

use std::collections::{BTreeMap, BTreeSet};

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::{
    BinOp, Callee, ConservedOp, Function, Import, Inst, MemTy, Module, Operand, ValTy, runtime,
};
use patina_wasm::abi::CoreSig;
use wit_parser::Resolve;

/// The ledger's functions, by name, and the shape each must have: what the host's
/// WIT interface declares.
const SHAPES: [(&str, &str); 10] = [
    // A run, or a call within one that can fail, starts.
    ("begin", "func()"),
    // The transaction started last ends, kept or undone: false when the outermost
    // ends still holding a value.
    ("end", "func(bool) -> bool"),
    // `count` of the kind made, for the reason given: the value held.
    ("mint", "func(string, s64, string) -> u32"),
    // `count` taken out of a cell, held now; none when it holds less.
    ("take", "func(u64, string, s64) -> option<u32>"),
    // A held value put into a cell, joining what it holds.
    ("put", "func(u64, string, u32)"),
    // How much a cell holds.
    ("value", "func(u64, string) -> s64"),
    // `count` split off a held value, held on its own; none when it holds less.
    ("split", "func(u32, s64) -> option<u32>"),
    // The second held value joins the first.
    ("merge", "func(u32, u32)"),
    // A held value ended, for the reason given.
    ("burn", "func(u32, string)"),
    // How much a held value is.
    ("held-value", "func(u32) -> s64"),
];

/// `patina.ledger.take(handle, cell, cell_len, count) -> (status, held)`: the
/// ledger's `take`, its option made the IR's status (-1 taken, 0 not enough).
const TAKE: &str = "patina.ledger.take";
/// `patina.ledger.split(held, count) -> (status, held)`: the ledger's `split`, so.
const SPLIT: &str = "patina.ledger.split";
/// `patina.ledger.take_at(handle, unit, unit_len, path, path_len, count) -> (status,
/// held)`: [`TAKE`] from a map entry's cell ([`CELL`]).
const TAKE_AT: &str = "patina.ledger.take_at";
/// `patina.ledger.put_at(handle, unit, unit_len, path, path_len, held)`: the
/// ledger's `put` into a map entry's cell.
const PUT_AT: &str = "patina.ledger.put_at";
/// `patina.ledger.value_at(handle, unit, unit_len, path, path_len) -> value`: the
/// ledger's `value` of a map entry's cell.
const VALUE_AT: &str = "patina.ledger.value_at";
/// `patina.ledger.cell(unit, unit_len, path, path_len) -> (cell, cell_len)`: a map
/// entry's cell, its unit's prefix (`Bank.`) before the path the run made
/// (`boxes/7`).
const CELL: &str = "patina.ledger.cell";
/// `patina.ledger.nested_end(ok)`: a nested run's end, kept when `ok` is nonzero. A
/// nested end always answers true: only the outermost checks the run's balance.
const NESTED_END: &str = "patina.ledger.nested_end";

/// The host's ledger (`guest.ledger`), as the module imports its functions, checked
/// when the host loads.
#[derive(Clone, Debug)]
pub struct LedgerCalls {
    sigs: BTreeMap<&'static str, CoreSig>,
}

/// `guest.ledger`, checked: each function of the interface it names (`toy:host/ledger`)
/// in the WIT, of its shape.
pub(super) fn ledger_calls(
    resolve: &Resolve,
    interface: &str,
    version: &str,
) -> Result<LedgerCalls, String> {
    let mut sigs = BTreeMap::new();
    for (name, shape) in SHAPES {
        let named = format!("{interface}#{name}");
        let sig =
            super::members::import(resolve, &format!("ledger.{name}"), &named, shape, version)?;
        sigs.insert(name, sig);
    }
    Ok(LedgerCalls { sigs })
}

impl LedgerCalls {
    fn sig(&self, name: &str) -> &CoreSig {
        &self.sigs[name]
    }

    fn callee(&self, name: &str) -> Callee {
        let s = self.sig(name);
        Callee::Import {
            module: s.module.clone(),
            name: s.name.clone(),
        }
    }

    /// Every import of the ledger's: a module on a host with a ledger imports them
    /// all, since every run of it is a transaction.
    pub(super) fn imports(&self) -> Vec<Import> {
        SHAPES.iter().map(|(n, _)| self.sig(n).import()).collect()
    }

    /// At a run's start: its transaction begins.
    pub(super) fn begin(&self, b: &mut FnBuilder) {
        b.call(self.callee("begin"), vec![], &[]);
    }

    /// At a run's end: its transaction ends, kept when `keep` is nonzero. When it is
    /// kept and the run still holds a value, the host has undone it, and the run
    /// traps here, before anything of it is kept.
    pub(super) fn end(&self, b: &mut FnBuilder, keep: Operand) {
        let ok = b.call(self.callee("end"), vec![keep], &[ValTy::I32])[0];
        let lost = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(ok));
        b.if_(l(lost), |b| b.emit(Inst::Trap));
    }

    /// At the end of a run that keeps nothing (a served call that failed): its
    /// transaction undone.
    pub(super) fn undo(&self, b: &mut FnBuilder) {
        b.call(self.callee("end"), vec![i32c(0)], &[ValTy::I32]);
    }
}

/// Each [`Inst::Conserved`] of `m`'s functions made a call of the ledger's, and each
/// nested run a transaction inside the run's; then the functions those calls need.
/// Called before the host instructions are rewritten.
pub(super) fn lower(m: &mut Module, calls: &LedgerCalls) {
    let mut fs = std::mem::take(&mut m.functions);
    let mut used = BTreeSet::new();
    for f in &mut fs {
        let body = std::mem::take(&mut f.body);
        let rewritten = crate::rewrite::rewrite(body, |i, out| {
            op(m, calls, i, out, &mut used);
            Ok::<(), std::convert::Infallible>(())
        });
        f.body = match rewritten {
            Ok(b) => b,
            Err(never) => match never {},
        };
    }
    m.functions = fs;
    let at = used.contains(TAKE_AT) || used.contains(PUT_AT) || used.contains(VALUE_AT);
    if used.contains(TAKE) || used.contains(TAKE_AT) {
        m.functions.push(option_glue(TAKE, calls, "take", 4));
    }
    if used.contains(SPLIT) {
        m.functions.push(option_glue(SPLIT, calls, "split", 2));
    }
    if at {
        m.functions.push(cell_fn());
    }
    for (name, f) in [(TAKE_AT, TAKE_AT), (PUT_AT, PUT_AT), (VALUE_AT, VALUE_AT)] {
        if used.contains(name) {
            m.functions.push(at_fn(f, calls));
        }
    }
    if used.contains(NESTED_END) {
        m.functions.push(nested_end_fn(calls));
    }
}

/// One instruction, rewritten onto `out`: an op on a conserved value into its call,
/// a nested run's start and end with its transaction's. `used` gathers the
/// functions of this module's the calls name.
fn op(
    m: &mut Module,
    calls: &LedgerCalls,
    i: Inst,
    out: &mut Vec<Inst>,
    used: &mut BTreeSet<&'static str>,
) {
    let mut own = |name: &'static str| {
        used.insert(name);
        Callee::Func(name.into())
    };
    let (callee, args, results) = match i {
        Inst::RunBegin => {
            out.push(Inst::Call {
                callee: calls.callee("begin"),
                args: vec![],
                results: vec![],
            });
            out.push(Inst::RunBegin);
            return;
        }
        Inst::RunEnd { ok } => {
            out.push(Inst::Call {
                callee: own(NESTED_END),
                args: vec![ok.clone()],
                results: vec![],
            });
            out.push(Inst::RunEnd { ok });
            return;
        }
        Inst::Conserved { op, args, results } => {
            // A var's cell, by its unit's name and its own (`Bank.vault`); a unit's
            // prefix (`Bank.`), which a map entry's cell starts with. Each is text
            // in the module's data.
            let mut text = |s: String| {
                let n = s.len() as i32;
                [Operand::Data(m.data(s.into_bytes())), i32c(n)]
            };
            let a = args;
            match op {
                ConservedOp::Mint { kind } => {
                    let [d, n] = text(kind);
                    let mut xs = vec![d, n];
                    xs.extend(a);
                    (calls.callee("mint"), xs, results)
                }
                ConservedOp::Take { unit, var } => {
                    let [d, n] = text(format!("{unit}.{var}"));
                    (own(TAKE), vec![a[0].clone(), d, n, a[1].clone()], results)
                }
                ConservedOp::Put { unit, var } => {
                    let [d, n] = text(format!("{unit}.{var}"));
                    let xs = vec![a[0].clone(), d, n, a[1].clone()];
                    (calls.callee("put"), xs, results)
                }
                ConservedOp::ValueOf { unit, var } => {
                    let [d, n] = text(format!("{unit}.{var}"));
                    (calls.callee("value"), vec![a[0].clone(), d, n], results)
                }
                ConservedOp::Split => (own(SPLIT), a, results),
                ConservedOp::Merge => (calls.callee("merge"), a, results),
                ConservedOp::Burn => (calls.callee("burn"), a, results),
                ConservedOp::HeldValue => (calls.callee("held-value"), a, results),
                // The handle, the unit's prefix, the entry's path, then the rest.
                ConservedOp::TakeAt { unit } => {
                    (own(TAKE_AT), entry(text(format!("{unit}.")), a), results)
                }
                ConservedOp::PutAt { unit } => {
                    (own(PUT_AT), entry(text(format!("{unit}.")), a), results)
                }
                ConservedOp::ValueOfAt { unit } => {
                    (own(VALUE_AT), entry(text(format!("{unit}.")), a), results)
                }
            }
        }
        other => {
            out.push(other);
            return;
        }
    };
    out.push(Inst::Call {
        callee,
        args,
        results,
    });
}

/// An `…At` op's values with its unit's prefix after the handle: the handle, the
/// prefix, the entry's path, then the rest.
fn entry(prefix: [Operand; 2], a: Vec<Operand>) -> Vec<Operand> {
    let mut xs = vec![a[0].clone()];
    xs.extend(prefix);
    xs.extend(a.into_iter().skip(1));
    xs
}

/// `name(params…) -> (status, held)` over the ledger's `function`, which answers an
/// `option<u32>` through a return area after its `params` flat values: the case's
/// byte, then the value at four. Taken, the status is -1; none, 0 (the conserved
/// error's first case, not enough).
fn option_glue(name: &str, calls: &LedgerCalls, function: &str, params: usize) -> Function {
    let sig = calls.sig(function);
    let mut b = FnBuilder::new(name, sig.params[..params].to_vec(), vec![ValTy::I32; 2]);
    let area = b.call_fn(runtime::ALLOC, vec![i32c(8), i32c(4)], &[ValTy::I32])[0];
    let mut args: Vec<Operand> = (0..params).map(|i| l(b.param(i))).collect();
    args.push(l(area));
    b.call(calls.callee(function), args, &[]);
    let some = b.load(MemTy::U8, l(area), 0);
    let held = b.load(MemTy::I32, l(area), 4);
    let status = b.bin32(BinOp::Sub, i32c(0), l(some));
    b.ret(vec![l(status), l(held)]);
    b.finish()
}

/// [`CELL`]: the unit's prefix and the entry's path, one after the other, in the
/// run's heap.
fn cell_fn() -> Function {
    let mut b = FnBuilder::new(CELL, vec![ValTy::I32; 4], vec![ValTy::I32; 2]);
    let (unit, unit_len, path, path_len) = (b.param(0), b.param(1), b.param(2), b.param(3));
    let n = b.bin32(BinOp::Add, l(unit_len), l(path_len));
    let at = b.call_fn(runtime::ALLOC, vec![l(n), i32c(1)], &[ValTy::I32])[0];
    b.emit(Inst::Copy {
        dst: l(at),
        src: l(unit),
        len: l(unit_len),
    });
    let rest = b.bin32(BinOp::Add, l(at), l(unit_len));
    b.emit(Inst::Copy {
        dst: l(rest),
        src: l(path),
        len: l(path_len),
    });
    b.ret(vec![l(at), l(n)]);
    b.finish()
}

/// [`TAKE_AT`], [`PUT_AT`] or [`VALUE_AT`]: the entry's cell made ([`CELL`]), then
/// the ledger's `take`, `put` or `value` of it.
fn at_fn(name: &str, calls: &LedgerCalls) -> Function {
    let (params, results, then): (usize, Vec<ValTy>, Callee) = match name {
        TAKE_AT => (6, vec![ValTy::I32; 2], Callee::Func(TAKE.into())),
        PUT_AT => (6, vec![], calls.callee("put")),
        _ => (5, vec![ValTy::I64], calls.callee("value")),
    };
    let mut ps = vec![ValTy::I64, ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32];
    match name {
        TAKE_AT => ps.push(ValTy::I64),
        PUT_AT => ps.push(ValTy::I32),
        _ => {}
    }
    debug_assert_eq!(ps.len(), params);
    let mut b = FnBuilder::new(name, ps, results.clone());
    let cell_args = (1..5).map(|i| l(b.param(i))).collect();
    let cell = b.call_fn(CELL, cell_args, &[ValTy::I32; 2]);
    let mut args = vec![l(b.param(0)), l(cell[0]), l(cell[1])];
    args.extend((5..params).map(|i| l(b.param(i))));
    let r = b.call(then, args, &results);
    b.ret(r.into_iter().map(l).collect());
    b.finish()
}

/// [`NESTED_END`]: the ledger's `end`, its answer dropped.
fn nested_end_fn(calls: &LedgerCalls) -> Function {
    let mut b = FnBuilder::new(NESTED_END, vec![ValTy::I32], vec![]);
    let ok = b.param(0);
    let keep = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(ok));
    let keep = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(keep));
    b.call(calls.callee("end"), vec![l(keep)], &[ValTy::I32]);
    b.ret(vec![]);
    b.finish()
}
