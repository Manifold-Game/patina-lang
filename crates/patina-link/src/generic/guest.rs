//! What a generic host's `guest` section routes through its own members: the core's
//! `print(…)`, and the vars a persist modifier marks, loaded when a unit's frame is
//! made and saved after each run ([`super::persist`]).

use std::collections::{BTreeMap, BTreeSet};

use patina_host::BindingId;
use patina_host::description::Guest;
use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::{BinOp, Callee, Function, Inst, Module, Operand, ValTy, runtime};
use patina_sema::{HostPrelude, Ty, UnitSig};
use patina_wasm::abi::Layouts;
use wit_parser::Resolve;

use super::persist::Persist;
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

/// The members and functions `guest` names, each checked against what its role
/// needs: `print`'s in the prelude, `persist`'s in the WIT (`resolve`, its contract
/// at `version`).
pub(super) fn calls(
    guest: &Guest,
    prelude: &HostPrelude,
    plans: &BTreeMap<BindingId, CallPlan>,
    (resolve, layouts, version): (&Resolve, &Layouts, &str),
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
        Some(p) => Some(super::persist::calls(resolve, layouts, p, version)?),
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

/// The keys a persisted var is looked for under, the first that keeps anything: its
/// own ([`key`]), then those of its old names, newest first (`saved var coins = 0 was
/// gold`), which only a release before the rename wrote.
pub fn keys(unit: &UnitSig, var: &patina_sema::items::VarSig) -> Vec<String> {
    std::iter::once(&var.name)
        .chain(&var.was)
        .map(|name| key(unit, name))
        .collect()
}
