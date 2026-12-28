//! A call onto another carrier's unit of the mod's own, through the host: on a host
//! that keeps a copy of each unit for each handle (`guest.instances`) and routes
//! calls (`guest.mods.call`).
//!
//! Lowering makes `other.Health.heal(2)` a call of `patina.remote.Health.heal(handle,
//! id, params…)`. On such a host that entry is made here, as another mod's
//! function's is ([`super::abi`]):
//!
//! - on the run's own handle ([`patina_ir::RUN_HANDLE`]) it calls the function
//!   directly, on the run's frames ([`patina_ir::RUN_CTX`]);
//! - on another, it calls the host ([`super::CALL`]) with the mod's own unit and
//!   function ids and the target's handle. The host routes it back to this mod
//!   ([`super::Router::route`], by the table's `own` lines), and serves it in a run
//!   of its own about that handle ([`super::SERVE`]): its frames loaded, the function
//!   run, what it raised heard, its tasks kept, its state saved. So the function may
//!   start a task and `emit`, each on its own carrier, and a function that waits
//!   answers from a task of its own on that carrier, as one called from another mod
//!   does ([`super::waiting`]).
//!
//! A call back into a run in progress (this handle's, or one further out) is
//! refused by the host, which traps the caller ([`super::Router::enter`]): so the
//! caller's frames never change under it, and no guard sends them to the host
//! around the call.
//!
//! A waiting function's call (`other.Bell.toll(3)`, where `toll` waits) is lowered as
//! `patina.remote.Bell.toll~begin`, whose answer is the key the result comes on: the
//! entry gives `answer_key(unit, task, handle)` ([`super::ANSWER_KEY`]), the key the
//! task's end sends on, whether the task was started here or through the host.

use std::collections::BTreeSet;

use patina_ir::build::{FnBuilder, l};
use patina_ir::lower::{flat, flat_result};
use patina_ir::{BinOp, Expr, Function, Local, Module, ValTy};
use patina_sema::{FnSig, Ty, UnitSig};

use super::abi::call_through;
use super::{CallAbi, Served};
use crate::{guards, scan, wire};

const REMOTE: &str = "patina.remote.";
const GUARD: &str = "patina.guard.remote.";
const BULK: &str = "patina.bulk.";

/// One function of the mod's own that its code calls onto another carrier.
pub(super) struct OwnCall {
    /// The name lowering calls it by (`Health.heal`, `Bell.toll~begin`).
    pub called: String,
    /// The unit it is of, and its id.
    pub unit: u64,
    unit_index: usize,
    /// The function it calls through the host by: `called`'s id.
    pub function: u64,
    /// The function that waits, when `called` starts its task (`Bell.toll`).
    pub waits: Option<String>,
    /// Its values' types, what it gives back and what it fails with.
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub fails: Option<Ty>,
}

impl CallAbi<'_> {
    /// Every function of the mod's own that `m`'s code calls onto another carrier:
    /// by name (`patina.remote.<Unit.fn>`), through a bulk read of a `pub var`
    /// (`patina.bulk.<getter>`), and through a trait onto a unit of the mod's own.
    /// None unless calls onto another carrier go through the host
    /// ([`CallAbi::carriers`]).
    pub(super) fn own_calls(&self, m: &Module) -> Result<Vec<OwnCall>, String> {
        if !self.carriers {
            return Ok(Vec::new());
        }
        let own = |p: &str| -> BTreeSet<String> {
            scan::called_with_prefix(m, p)
                .into_iter()
                .filter(|q| !q.contains("::"))
                .collect()
        };
        let mut names = own(REMOTE);
        names.extend(own(BULK));
        for (t, tr) in self.prelude.traits.iter().enumerate() {
            for tf in &tr.fns {
                let name = format!("{}.{}", tr.name, tf.name);
                let called = scan::module_calls(m, &patina_ir::trait_entry(&name))
                    || scan::module_calls(m, &patina_ir::trait_each_entry(&name));
                if called {
                    names.extend(
                        self.own_offers(t as u16, &tf.name, false)
                            .into_iter()
                            .map(|(_, q)| q),
                    );
                }
            }
        }
        names.into_iter().map(|q| self.own_call(&q)).collect()
    }

    /// What lowering's `patina.remote.<q>` calls, from the mod's units.
    fn own_call(&self, q: &str) -> Result<OwnCall, String> {
        let (ci, f) = (self.units.iter().enumerate())
            .find_map(|(ci, u)| u.fns.iter().find(|f| f.qualified == q).map(|f| (ci, f)))
            .ok_or_else(|| {
                format!("the mod's code calls `{q}` on another carrier, and no unit has it")
            })?;
        let u = &self.units[ci];
        let waits = waiting_of(u, q);
        if let Some(why) = self.prelude.not_callable(waits.unwrap_or(f)) {
            return Err(format!(
                "`{q}` is called on another carrier, through the host, and {why}"
            ));
        }
        let waiting = waits.map(|w| w.qualified.clone());
        let (ret, fails) = match waits {
            // Its answer is the key the result comes on.
            Some(_) => (Ty::Int, None),
            None => (f.ret, f.fails),
        };
        Ok(OwnCall {
            called: q.to_string(),
            unit: super::unit_id(self.mod_id, &u.name),
            unit_index: ci,
            function: super::function_id(self.mod_id, q),
            waits: waiting,
            params: f.params.iter().map(|p| p.ty).collect(),
            ret,
            fails,
        })
    }

    /// The table's `own` lines: each function of [`CallAbi::own_calls`], which the
    /// host routes back to this mod alone.
    pub(super) fn own_lines(&self, calls: &[OwnCall]) -> Vec<Served> {
        calls
            .iter()
            .map(|c| {
                let u = &self.units[c.unit_index];
                let sig = match &c.waits {
                    Some(w) => {
                        let f = u
                            .fns
                            .iter()
                            .find(|f| f.qualified == *w)
                            .expect("its unit's");
                        self.sig(&f.name, &c.params, f.ret, None, true)
                    }
                    None => {
                        let name = c.called.rsplit_once('.').map_or(&*c.called, |(_, f)| f);
                        self.sig(name, &c.params, c.ret, c.fails, false)
                    }
                };
                Served {
                    unit: c.unit,
                    function: c.function,
                    signature: sig,
                    name: format!("{}::{}", self.mod_id, c.called),
                }
            })
            .collect()
    }

    /// The entries `m`'s code calls onto other carriers of the mod's own units, made:
    /// `patina.remote.<q>` for each of `calls`, and each guard lowering asks of one,
    /// which always says the frames stay (the module docs).
    pub(super) fn carrier_fns(
        &self,
        m: &Module,
        calls: &[OwnCall],
    ) -> Result<Vec<Function>, String> {
        let mut out = Vec::new();
        for c in calls {
            out.push(self.carrier_entry(m, c)?);
        }
        for q in scan::called_with_prefix(m, GUARD)
            .into_iter()
            .filter(|q| !q.contains("::"))
        {
            let guard = format!("{GUARD}{q}");
            out.push(match scan::call_arity(m, &guard) {
                Some(3) => guards::remote_guard_never_framed_fn(&guard),
                _ => guards::remote_guard_never_fn(&guard),
            });
        }
        for q in scan::called_with_prefix(m, super::waiting::REMOTE_ANSWER)
            .into_iter()
            .filter(|q| !q.contains("::"))
        {
            out.push(self.own_answer_entry(&q)?);
        }
        Ok(out)
    }

    /// `patina.remote.<q>(handle, id, params…) -> results`: `q` on the run's own
    /// handle directly, else through the host.
    fn carrier_entry(&self, m: &Module, c: &OwnCall) -> Result<Function, String> {
        let f = m
            .function(&c.called)
            .ok_or_else(|| format!("`{}` has no body in the module", c.called))?;
        let results = flat_result(c.ret, c.fails);
        if c.waits.is_none() && f.results != results {
            return Err(format!(
                "`{}` gives back other values than it says",
                c.called
            ));
        }
        let mut params = vec![ValTy::I64, ValTy::I64];
        for t in &c.params {
            params.extend(flat(*t));
        }
        let mut b = FnBuilder::new(
            patina_ir::remote_entry(&c.called),
            params.clone(),
            results.clone(),
        );
        let (target, id) = (b.param(0), b.param(1));
        let args: Vec<Local> = (2..params.len()).map(|i| b.param(i)).collect();
        let here = b.call_fn(patina_ir::RUN_HANDLE, vec![], &[ValTy::I64])[0];
        let here = b.bin64(BinOp::Eq, l(here), l(target));
        let fresults = f.results.clone();
        b.if_(l(here), |b| {
            let ctx = b.call_fn(patina_ir::RUN_CTX, vec![], &[ValTy::I32])[0];
            let mut call_args = vec![l(ctx), l(target), l(id)];
            call_args.extend(args.iter().map(|a| l(*a)));
            let r = b.call_fn(&c.called, call_args, &fresults);
            let back = match c.waits {
                Some(_) => vec![l(self.answer_key(b, c.unit, r[0], target))],
                None => r.into_iter().map(l).collect(),
            };
            b.ret(back);
        });
        let ids = (c.unit, c.function);
        let outs = call_through(
            &mut b,
            ids,
            l(target),
            &c.params,
            &args,
            c.ret,
            c.fails,
            &results,
        );
        b.ret(outs.into_iter().map(l).collect());
        Ok(b.finish())
    }

    /// `patina.remote_answer.<q>(bytes, len) -> results…`: the result a waiting
    /// call onto another carrier was answered with, read.
    fn own_answer_entry(&self, q: &str) -> Result<Function, String> {
        let f = (self.units.iter())
            .find_map(|u| u.fns.iter().find(|f| f.qualified == q))
            .ok_or_else(|| format!("the mod's code waits on `{q}`, and no unit has it"))?;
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
}

/// The function of `u` that waits whose task `begin` starts (`Bell.toll` of
/// `Bell.toll~begin`), when `begin` is one.
fn waiting_of<'u>(u: &'u UnitSig, begin: &str) -> Option<&'u FnSig> {
    u.fns
        .iter()
        .find(|f| f.waits && patina_sema::waiting::begin_name(&f.qualified) == begin)
}
