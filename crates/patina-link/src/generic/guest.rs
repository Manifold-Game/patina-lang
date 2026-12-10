//! What a generic host's `guest` section routes through its own members: the core's
//! `print(…)`, and the vars a persist modifier marks, loaded when a unit's frame is
//! made and saved after each run.

use std::collections::{BTreeMap, BTreeSet};

use patina_host::BindingId;
use patina_host::description::Guest;
use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::frame::{FrameLayout, Stored, stored};
use patina_ir::lower::flat;
use patina_ir::{BinOp, Callee, Function, Inst, Local, MemTy, Module, Operand, ValTy, runtime};
use patina_sema::{HostPrelude, Ty, UnitSig};

use crate::abi::CallPlan;
use crate::scan;

/// The members a host's `guest` section names, found in its prelude when it loads.
#[derive(Clone, Debug, Default)]
pub struct GuestCalls {
    /// The member the core's `print(…)` writes through: one `string` in, nothing out.
    pub print: Option<BindingId>,
    /// How a persisted var is loaded and saved.
    pub persist: Option<Persist>,
}

/// The two members that keep persisted vars, and the type of value they keep.
#[derive(Clone, Debug)]
pub struct Persist {
    /// `(key: string) -> T?`.
    pub load: BindingId,
    /// `(key: string, value: T)`.
    pub save: BindingId,
    /// `T`: a value of one flat value, whose `T?` is a flag and it.
    pub ty: Ty,
}

/// The members `guest` names, each checked against what its role needs.
pub(super) fn calls(
    guest: &Guest,
    prelude: &HostPrelude,
    plans: &BTreeMap<BindingId, CallPlan>,
) -> Result<GuestCalls, String> {
    let print = match guest.print.as_deref() {
        None => None,
        Some(target) => {
            let (id, params, result) = member(prelude, plans, target, "print")?;
            if params != [Ty::Str] || result != Ty::Unit {
                return Err(format!(
                    "host.json: `guest.print` names `{target}`, which must take one `string` and give nothing"
                ));
            }
            Some(id)
        }
    };
    let persist = match &guest.persist {
        None => None,
        Some(p) => {
            let (load, lparams, lresult) = member(prelude, plans, &p.load, "persist.load")?;
            let (save, sparams, sresult) = member(prelude, plans, &p.save, "persist.save")?;
            let ty = match lresult {
                Ty::Opt(t) => *t,
                _ => Ty::Error,
            };
            let keeps_one = matches!(stored(ty), Stored::I64 | Stored::F64) && !ty.has_niche();
            if lparams != [Ty::Str] || !keeps_one {
                return Err(format!(
                    "host.json: `guest.persist.load` names `{}`, which must take the key (a `string`) and give an `int?` or a `float?`",
                    p.load
                ));
            }
            if sparams != [Ty::Str, ty] || sresult != Ty::Unit {
                return Err(format!(
                    "host.json: `guest.persist.save` names `{}`, which must take the key (a `string`) and the value the load gives, and give nothing",
                    p.save
                ));
            }
            Some(Persist { load, save, ty })
        }
    };
    Ok(GuestCalls { print, persist })
}

/// Member `target` (`Console.print`) of the prelude, its parameters' and result's
/// types: one the generic backend calls, and that can't fail.
fn member(
    prelude: &HostPrelude,
    plans: &BTreeMap<BindingId, CallPlan>,
    target: &str,
    role: &str,
) -> Result<(BindingId, Vec<Ty>, Ty), String> {
    let m = prelude
        .all_members()
        .find(|m| m.target.as_deref() == Some(target))
        .ok_or_else(|| {
            format!("host.json: `guest.{role}` names `{target}`, which the prelude doesn't declare")
        })?;
    if !plans.contains_key(&m.id) || m.fails.is_some() {
        return Err(format!(
            "host.json: `guest.{role}` names `{target}`, which must be a host function that can't fail"
        ));
    }
    Ok((m.id, m.params.iter().map(|p| p.ty).collect(), m.result))
}

/// A `patina.print.<level>(text, len, site)` for each level the module's code
/// prints at: the line, through the host's print member, which takes one string; a
/// warning or an error starts with its level's words
/// ([`patina_ir::PRINT_LEVEL_WORDS`]). A host that names none leaves them out, and a
/// mod that prints doesn't link (it says so).
pub(super) fn print_fns(m: &mut Module, print: Option<BindingId>) -> Vec<Function> {
    let Some(binding) = print else {
        return Vec::new();
    };
    let mut levels = BTreeSet::new();
    for f in &m.functions {
        scan::each_inst(&f.body, &mut |i| {
            if let Inst::Call {
                callee: Callee::Func(name),
                ..
            } = i
                && let Some(level) = name.strip_prefix(patina_ir::PRINT)
            {
                levels.insert(level.to_string());
            }
        });
    }
    levels
        .into_iter()
        .map(|level| {
            let name = format!("{}{level}", patina_ir::PRINT);
            let words = patina_ir::print_level_words(level.parse().unwrap_or(0)).as_bytes();
            let words = (!words.is_empty()).then(|| (m.data(words), words.len() as i32));
            let mut b = FnBuilder::new(name, vec![ValTy::I32; 3], vec![]);
            let (text, len) = (b.param(0), b.param(1));
            let args = match words {
                None => vec![l(text), l(len)],
                // The level's words, then the line, in a string of their own.
                Some((data, n)) => {
                    let total = b.bin32(BinOp::Add, l(len), i32c(n));
                    let at = b.call_fn(runtime::ALLOC, vec![l(total), i32c(1)], &[ValTy::I32])[0];
                    b.emit(Inst::Copy {
                        dst: l(at),
                        src: Operand::Data(data),
                        len: i32c(n),
                    });
                    let rest = b.bin32(BinOp::Add, l(at), i32c(n));
                    b.emit(Inst::Copy {
                        dst: l(rest),
                        src: l(text),
                        len: l(len),
                    });
                    vec![l(at), l(total)]
                }
            };
            b.emit(Inst::HostCall {
                binding,
                args,
                results: vec![],
            });
            b.finish()
        })
        .collect()
}

/// The key a persisted var is kept under: its unit's name and its own
/// (`Counter.best`).
pub fn key(unit: &UnitSig, var: &str) -> String {
    format!("{}.{var}", unit.name)
}

/// That every persisted var of the mod is of the type the host keeps.
pub(super) fn check_persisted(units: &[UnitSig], persist: Option<&Persist>) -> Result<(), String> {
    for c in units {
        for v in c.vars.iter().filter(|v| v.persist) {
            match persist {
                None => {
                    return Err(format!(
                        "`{}` is persisted, and this host keeps no vars (`host.json` names no `guest.persist`)",
                        key(c, &v.name)
                    ));
                }
                Some(p) if v.ty != p.ty => {
                    return Err(format!(
                        "`{}` is persisted, and this host keeps only values of type `{}`",
                        key(c, &v.name),
                        p.ty
                    ));
                }
                Some(_) => {}
            }
        }
    }
    Ok(())
}

/// The memory type of a persisted value's one flat value.
fn mem_ty(ty: Ty) -> (MemTy, ValTy) {
    match flat(ty)[0] {
        ValTy::F64 => (MemTy::F64, ValTy::F64),
        _ => (MemTy::I64, ValTy::I64),
    }
}

/// In a frame's making: unit `c`'s persisted vars, each loaded from the host into
/// frame `f` when the host keeps a value for it (else it keeps its starting value).
pub(super) fn load_persisted(
    b: &mut FnBuilder,
    m: &mut Module,
    f: Local,
    c: &UnitSig,
    layout: &FrameLayout,
    persist: Option<&Persist>,
) {
    let Some(p) = persist else { return };
    for (i, v) in c.vars.iter().enumerate().filter(|(_, v)| v.persist) {
        let key = key(c, &v.name);
        let n = key.len() as i32;
        let d = m.data(key.into_bytes());
        let (mt, vt) = mem_ty(p.ty);
        let results = vec![b.local(ValTy::I32), b.local(vt)];
        b.emit(Inst::HostCall {
            binding: p.load,
            args: vec![Operand::Data(d), i32c(n)],
            results: results.clone(),
        });
        let offset = layout.var(i).offset;
        b.if_(l(results[0]), |b| b.store(mt, l(f), offset, l(results[1])));
    }
}

/// After a run: every unit's persisted vars, saved to the host from their frames
/// (`table` holds each unit's frame).
pub(super) fn save_persisted(
    b: &mut FnBuilder,
    m: &mut Module,
    table: Local,
    units: &[UnitSig],
    layouts: &[FrameLayout],
    persist: Option<&Persist>,
) {
    let Some(p) = persist else { return };
    for (ci, (c, layout)) in units.iter().zip(layouts).enumerate() {
        if !c.vars.iter().any(|v| v.persist) {
            continue;
        }
        let f = b.load(MemTy::I32, l(table), (ci * 4) as u32);
        for (i, v) in c.vars.iter().enumerate().filter(|(_, v)| v.persist) {
            let key = key(c, &v.name);
            let n = key.len() as i32;
            let d = m.data(key.into_bytes());
            let (mt, _) = mem_ty(p.ty);
            let value = b.load(mt, l(f), layout.var(i).offset);
            b.emit(Inst::HostCall {
                binding: p.save,
                args: vec![Operand::Data(d), i32c(n), l(value)],
                results: vec![],
            });
        }
    }
}
