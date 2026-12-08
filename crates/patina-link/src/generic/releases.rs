//! A generic host's releases: the version its saved vars are kept at, and the
//! `upgrade(old)` that reads a copy an older release kept.
//!
//! A unit's persisted vars (the toy's `saved`, `guest.persist`) are one saved part
//! ([`saved_part`]), which the shape ledger versions: a release that changes them
//! gives the part its next version. After each run the host's store keeps, beside
//! each var (`Counter.best`), the version the unit's vars were kept at
//! (`Counter--version`, [`version_key`]: a name no var has). A module's first run
//! loads them; when the store's version is older than this build's and the unit
//! writes `upgrade(old)`, the upgrade runs there, once, after the vars are loaded by
//! name: `old.best` is the store's `Counter.best`, as the older release kept it
//! ([`functions`]). A copy the store keeps no version of is no older copy.
//!
//! The vars a module keeps between its own runs ([`super::keep`]) are a running
//! mod's, carried into a new build of it by name ([`crate::carry`]): only what the
//! host's store keeps crosses a release.

use patina_backend::{LinkInput, SavedPart};
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::{UPGRADE_MARK, flat, upgrade_old};
use patina_ir::{BinOp, Function, Inst, Local, Module, Operand, UnOp, ValTy};
use patina_sema::{BodyRef, Ty, UnitSig};

use super::guest::{self, Persist};

/// The part a host keeps unit `c`'s persisted vars in, when it keeps any
/// (`guest.persist`): keyed by the unit ([`SavedPart::local_id`]), its members the
/// vars a persist modifier marks.
pub fn saved_part(c: &UnitSig, persist: Option<&Persist>) -> Option<SavedPart> {
    persist?;
    let members: Vec<usize> = (0..c.vars.len()).filter(|&i| c.vars[i].persist).collect();
    (!members.is_empty()).then(|| SavedPart {
        local_id: patina_sema::items::snake(&c.name),
        settings: false,
        members,
    })
}

/// A persisted var's kind, as the shape ledger records it and the reload check
/// reads it: its one flat value's, in the core's words for kinds (`I64`, `F64`).
/// A store keeps an `int` or a `float` ([`Persist::ty`]).
pub fn kind(ty: Ty) -> String {
    match flat(ty).first() {
        Some(ValTy::F64) => "F64".into(),
        _ => "I64".into(),
    }
}

/// The key the version unit `c`'s persisted vars were kept at is kept under, in the
/// host's store beside them (`Counter--version`).
pub fn version_key(c: &UnitSig) -> String {
    format!("{}--version", c.name)
}

/// What a build knows of its releases: each unit's version, and its upgrade.
pub(super) struct Releases {
    /// Each unit's persisted vars' version, by unit: 0 for a unit that keeps none.
    versions: Vec<u16>,
    /// The function each unit's `upgrade(old)` was lowered as, by unit.
    upgrades: Vec<Option<String>>,
}

impl Releases {
    /// The releases of the mod `input` links, on a host that keeps its persisted
    /// vars through `persist`.
    pub(super) fn of(input: &LinkInput<'_>, persist: Option<&Persist>) -> Releases {
        let versions = input
            .units
            .iter()
            .map(|c| saved_part(c, persist).map_or(0, |p| (input.persist)(&p.local_id)))
            .collect();
        let mut upgrades = vec![None; input.units.len()];
        for (ci, body, lowered) in &input.bodies {
            if matches!(body, BodyRef::Upgrade) && saved_part(&input.units[*ci], persist).is_some()
            {
                upgrades[*ci] = Some(lowered.function.name.clone());
            }
        }
        Releases { versions, upgrades }
    }

    /// Each unit's persisted vars' version, by unit (0 for none).
    pub(super) fn versions(&self) -> &[u16] {
        &self.versions
    }
}

/// `patina.upgrade.old.<Unit>.<name>() -> (there, value)` for each old field an
/// upgrade reads, from the host's store, and `patina.upgrade.mark(var)`, which a
/// generic host needs nothing of: the vars an upgrade leaves keep what was loaded.
pub(super) fn functions(
    m: &mut Module,
    units: &[UnitSig],
    persist: Option<&Persist>,
) -> Vec<Function> {
    let Some(p) = persist else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut any = false;
    for c in units.iter().filter(|c| saved_part(c, persist).is_some()) {
        let Some(up) = &c.upgrade else { continue };
        any = true;
        for (name, ty) in &up.old_fields {
            let mut results = vec![ValTy::I32];
            results.extend(flat(*ty));
            let mut b = FnBuilder::new(upgrade_old(&c.name, name), vec![], results);
            if *ty == p.ty {
                let (there, value) = load(&mut b, m, p, &guest::key(c, name));
                b.ret(vec![l(there), l(value)]);
            } else {
                // The store keeps one type: an older field of another was never kept.
                let none = std::iter::once(i32c(0)).chain(flat(*ty).into_iter().map(|t| match t {
                    ValTy::I32 => i32c(0),
                    ValTy::I64 => i64c(0),
                    _ => Operand::F64(0),
                }));
                b.ret(none.collect());
            }
            out.push(b.finish());
        }
    }
    if any {
        let mut b = FnBuilder::new(UPGRADE_MARK, vec![ValTy::I32], vec![]);
        b.ret(vec![]);
        out.push(b.finish());
    }
    out
}

/// What the store keeps under `key`: whether it keeps a value, and the value.
fn load(b: &mut FnBuilder, m: &mut Module, p: &Persist, key: &str) -> (Local, Local) {
    let n = key.len() as i32;
    let d = m.data(key.as_bytes().to_vec());
    let vt = flat(p.ty)[0];
    let results = vec![b.local(ValTy::I32), b.local(vt)];
    b.emit(Inst::HostCall {
        binding: p.load,
        args: vec![Operand::Data(d), i32c(n)],
        results: results.clone(),
    });
    (results[0], results[1])
}

/// In a module's first run, after its units' persisted vars are loaded (`ctx`, the
/// run's frame table): each unit whose store keeps a version older than this
/// build's runs its `upgrade(old)`.
pub(super) fn upgrade(
    b: &mut FnBuilder,
    m: &mut Module,
    ctx: Local,
    units: &[UnitSig],
    r: &Releases,
    persist: Option<&Persist>,
) {
    let Some(p) = persist else { return };
    for (ci, c) in units.iter().enumerate() {
        let Some(function) = &r.upgrades[ci] else {
            continue;
        };
        let (there, v) = load(b, m, p, &version_key(c));
        let v = match flat(p.ty)[0] {
            ValTy::F64 => b.un(UnOp::F64ToI64, ValTy::F64, l(v)),
            _ => v,
        };
        let older = b.bin64(BinOp::LtS, l(v), i64c(i64::from(r.versions[ci])));
        let run = b.bin32(BinOp::And, l(there), l(older));
        b.if_(l(run), |b| {
            b.call_fn(function, vec![l(ctx), i64c(0), i64c(0)], &[]);
        });
    }
}

/// After a run: the version each unit's persisted vars were kept at, beside them in
/// the host's store.
pub(super) fn save_versions(
    b: &mut FnBuilder,
    m: &mut Module,
    units: &[UnitSig],
    r: &Releases,
    persist: Option<&Persist>,
) {
    let Some(p) = persist else { return };
    for (ci, c) in units.iter().enumerate() {
        if saved_part(c, persist).is_none() {
            continue;
        }
        let key = version_key(c);
        let n = key.len() as i32;
        let d = m.data(key.into_bytes());
        let version = i64::from(r.versions[ci]);
        let value = match flat(p.ty)[0] {
            ValTy::F64 => Operand::F64((version as f64).to_bits()),
            _ => i64c(version),
        };
        b.emit(Inst::HostCall {
            binding: p.save,
            args: vec![Operand::Data(d), i32c(n), value],
            results: vec![],
        });
    }
}
