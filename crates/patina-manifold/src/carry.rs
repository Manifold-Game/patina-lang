//! The run's player across mods [B6; the owner's Q34 and Q38, 2026-12-05].
//!
//! A call into another mod's `pub fn` (directly, through a trait, on an item, of a
//! struct, or on each thing of a list) runs under the callee mod's permissions,
//! and the player whose run it is follows the call: before each call the caller
//! carries its run's player to the engine (`calls.carry-player`), and the callee's
//! entries the engine calls (`plugin-calls`, `plugin-block-calls`,
//! `plugin-item-calls`) make the run's player the one the engine names
//! (`calls.run-player`) for the call, then put it back. So the callee's edits are
//! checked as that player, bounded by the callee's own grant, and a player who has
//! left is refused (`actor-unknown`), never answered as the callee [Q33].
//!
//! Only against an engine that carries the player (`call_run_player`), and only in
//! a mod whose code acts as the run's player ([`Glue::acts`]).

use patina_ir::build::{FnBuilder, l};
use patina_ir::{Callee, Expr, Function, Inst, MemTy, Module, Operand, ValTy};

use crate::blocks::{ACTOR_HIGH, ACTOR_LOW, ACTOR_PEER};
use crate::glue::Glue;

/// `()`: the run's player carried to the next call into another mod, when the run
/// has one.
pub const CARRY: &str = "patina.run.carry";
/// `() -> (found, peer, high, low)`: the player the engine says the call into this
/// mod is part of.
pub const CALLED_FOR: &str = "patina.run.called_for";

/// The calls of `manifold:interop/calls` that enter another mod's function, each
/// of which takes the player carried before it (`call-script` computes and edits
/// nothing, so it carries none).
const CARRIED: [&str; 8] = [
    "call",
    "call-waiting",
    "call-on",
    "call-on-waiting",
    "call-on-item",
    "call-on-item-waiting",
    "call-struct",
    "call-each",
];

/// The entries the engine calls another mod's functions through.
pub const CALLED_ENTRIES: [&str; 3] = [
    "patina.export.call",
    "patina.export.block_call",
    "patina.export.item_call",
];

/// The names a mod's code calls another mod's functions by, before the glue that
/// makes the engine's calls of them is built, when what follows the prefix is a
/// dependency's function (`<mod>::<Component>.<fn>`, as [`LinkInput::foreign`]
/// names them): what tells, when the run's player is decided, that a mod may carry
/// it to another. The same prefixes name a call of the mod's own component on
/// another entity (`patina.remote.Duel.strike`), which runs inside the caller's run
/// and carries nothing.
///
/// [`LinkInput::foreign`]: crate::LinkInput::foreign
const REMOTE_PREFIXES: [&str; 3] = [
    "patina.remote.",
    "patina.remote_wait.",
    "patina.guard.remote.",
];

/// Whether the engine carries the run's player into another mod's call.
pub fn engine_carries(features: &std::collections::BTreeMap<String, bool>) -> bool {
    features.get("call_run_player") == Some(&true)
}

/// The calls through a trait: the trait's name follows the prefix.
const TRAIT_PREFIXES: [&str; 4] = [
    "patina.each.",
    "patina.trait.",
    "patina.guard.trait.",
    "patina.item_trait.",
];

/// Whether a mod's code calls another mod's functions: then its runs' player is
/// kept so it can follow the call [Q34]. A call of a dependency's function
/// (`foreign`'s) counts, and one through a trait only another mod could offer (its
/// own `pub` one or a dependency's), directly or on a struct a data value holds; a
/// call of the mod's own component on another entity, or through a trait only the
/// mod can name, stays in the mod. A mod that calls no other mod keeps no player at
/// a paused call's bottom, so its calls that wait may nest the engine's whole 32
/// frames deep.
pub fn calls_other_mods(
    m: &Module,
    prelude: &patina_sema::HostPrelude,
    foreign: &[patina_sema::UnitSig],
) -> bool {
    let offered_elsewhere =
        |t: &patina_sema::prelude::TraitSig| t.public || prelude.is_foreign(&t.name);
    let crosses = |name: &str| {
        if let Some(rest) = TRAIT_PREFIXES.iter().find_map(|p| name.strip_prefix(p)) {
            let t = rest.split('.').next().unwrap_or(rest);
            return prelude
                .traits
                .iter()
                .any(|x| x.name == t && offered_elsewhere(x));
        }
        // `patina.data.call_struct.<trait index>.<fn>`.
        if let Some(rest) = name.strip_prefix(patina_ir::DATA_CALL_STRUCT) {
            let t = rest.split('.').next().and_then(|t| t.parse::<usize>().ok());
            return t
                .and_then(|t| prelude.traits.get(t))
                .is_none_or(offered_elsewhere);
        }
        REMOTE_PREFIXES
            .iter()
            .find_map(|p| name.strip_prefix(p))
            .is_some_and(|qualified| {
                foreign
                    .iter()
                    .any(|c| c.fns.iter().any(|f| f.qualified == qualified))
            })
    };
    m.functions.iter().any(|f| {
        let mut found = false;
        patina_link::scan::each_inst(&f.body, &mut |i| {
            if let Inst::Call {
                callee: Callee::Func(name),
                ..
            } = i
                && crosses(name)
            {
                found = true;
            }
        });
        found
    })
}

/// Whether `module`/`name` is a call of `calls` that enters another mod.
fn is_carried(callee: &Callee) -> bool {
    match callee {
        Callee::Import { module, name } => {
            module.starts_with("manifold:interop/calls@") && CARRIED.contains(&name.as_str())
        }
        Callee::Func(_) => false,
    }
}

/// Each call into another mod in `body`, given the carry before it; whether any.
fn carry_in(body: &mut Vec<Inst>) -> bool {
    let mut any = false;
    let mut k = 0;
    while k < body.len() {
        match &mut body[k] {
            Inst::Block(inner) | Inst::Loop(inner) => any |= carry_in(inner),
            Inst::If {
                then, otherwise, ..
            } => {
                any |= carry_in(then);
                any |= carry_in(otherwise);
            }
            Inst::Call { callee, .. } if is_carried(callee) => {
                body.insert(
                    k,
                    Inst::Call {
                        callee: Callee::Func(CARRY.into()),
                        args: vec![],
                        results: vec![],
                    },
                );
                k += 1;
                any = true;
            }
            _ => {}
        }
        k += 1;
    }
    any
}

impl Glue<'_> {
    /// The run's player made to follow every call into another mod, and the
    /// entries other mods call made to run as the player each call carries
    /// [Q34, Q38]. After all the module's code is built.
    pub(crate) fn carry_run_player(&self, m: &mut Module) -> Result<(), String> {
        if !self.acts || !engine_carries(&self.bundle.description.features) {
            return Ok(());
        }
        let mut carries = false;
        for f in &mut m.functions {
            carries |= carry_in(&mut f.body);
        }
        if carries {
            let f = self.carry_fn(m)?;
            m.functions.push(f);
        }
        let mut wrapped = false;
        for entry in CALLED_ENTRIES {
            wrapped |= self.wrap_called(m, entry);
        }
        if wrapped {
            let f = self.called_for_fn(m)?;
            m.functions.push(f);
        }
        Ok(())
    }

    /// [`CARRY`]: `calls.carry-player` of the run's player, when it has one.
    fn carry_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:interop/calls@{}", self.resolved.version);
        let (carry, sig) = self.import(m, &iface, "carry-player")?;
        let g = self.actor_global(m);
        let mut b = FnBuilder::new(CARRY, vec![], vec![]);
        let rec = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        let mut failure = Ok(());
        b.if_(l(rec), |b| {
            let args: Vec<Operand> = [ACTOR_PEER, ACTOR_HIGH, ACTOR_LOW]
                .into_iter()
                .map(|at| l(b.load(MemTy::I64, l(rec), at)))
                .collect();
            if let Err(e) = self.checked(&sig, &args, b) {
                failure = Err(e);
                return;
            }
            b.emit(Inst::Call {
                callee: carry.clone(),
                args,
                results: vec![],
            });
        });
        failure?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`CALLED_FOR`]: `calls.run-player`, as `(found, peer, high, low)`.
    fn called_for_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:interop/calls@{}", self.resolved.version);
        let (run_player, sig) = self.import(m, &iface, "run-player")?;
        let ret = self.types.result_of(&iface, "run-player")?;
        let (po, player_ref) = self.types.option_payload(&ret)?;
        let (peer_off, _) = self.types.field(&player_ref, "peer")?;
        let (id_off, player_id) = self.types.field(&player_ref, "id")?;
        let (hi_off, _) = self.types.field(&player_id, "high")?;
        let (lo_off, _) = self.types.field(&player_id, "low")?;
        let mut b = FnBuilder::new(
            CALLED_FOR,
            vec![],
            vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64],
        );
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(32), 8);
        let args = vec![l(rp)];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: run_player,
            args,
            results: vec![],
        });
        let found = b.load(MemTy::U8, l(rp), 0);
        let peer = b.load(MemTy::I64, l(rp), po + peer_off);
        let hi = b.load(MemTy::I64, l(rp), po + id_off + hi_off);
        let lo = b.load(MemTy::I64, l(rp), po + id_off + lo_off);
        b.ret(vec![l(found), l(peer), l(hi), l(lo)]);
        Ok(b.finish())
    }

    /// The entry `name` (when the module has it) made to run as the player the
    /// engine says its call is part of: the entry renamed `<name>.inner`, and a
    /// function of the entry's name that sets the run's player, calls it, and puts
    /// the run's player back. Whether there was one.
    fn wrap_called(&self, m: &mut Module, name: &str) -> bool {
        let Some(at) = m.functions.iter().position(|f| f.name == name) else {
            return false;
        };
        let inner = format!("{name}.inner");
        m.functions[at].name = inner.clone();
        let (params, results) = (
            m.functions[at].params.clone(),
            m.functions[at].results.clone(),
        );
        let g = self.actor_global(m);
        let mut b = FnBuilder::new(name, params.clone(), results.clone());
        let r = b.call_fn(
            CALLED_FOR,
            vec![],
            &[ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64],
        );
        let before = Self::run_player_to(g, &mut b, l(r[0]), [l(r[1]), l(r[2]), l(r[3])]);
        let args = (0..params.len()).map(|k| l(b.param(k))).collect();
        let out = b.call_fn(&inner, args, &results);
        b.emit(Inst::SetGlobal(g, l(before)));
        b.ret(out.into_iter().map(l).collect());
        m.functions.push(b.finish());
        true
    }
}
