//! A generic host's releases: the version a unit's kept vars are at, and the
//! `upgrade(old)` that reads a copy an older release kept.
//!
//! What crosses a release, and where it is kept, is the host's ([`Releasing`]):
//!
//! - **In the host's store** ([`Releasing::Store`]), on a host of singletons that
//!   keeps the vars a persist modifier marks (the toy's `saved`, `guest.persist`).
//!   After each run the store keeps, beside each var (`Counter.best`), the version
//!   the unit's vars were kept at (`Counter--version`, [`version_key`]: a name no var
//!   has). A module's first run loads them; when the store's version is older than
//!   this build's and the unit writes `upgrade(old)`, the upgrade runs there, once,
//!   after the vars are loaded by name: `old.best` is the store's `Counter.best`, as
//!   the older release kept it ([`functions`]).
//! - **In each copy's bytes** ([`Releasing::Copies`]), on a host that keeps
//!   instances and releases new builds (`guest.instances.upgrade`): every var of a
//!   unit crosses, and each copy's bytes carry a record of the version they were kept
//!   at ([`crate::state::VERSION_RECORD`]). The host calls the module's `upgrade`
//!   export for each carrier when it releases: a run in which each copy an older
//!   version kept runs its unit's `upgrade(old)`, `old.x` read from that copy's own
//!   record of `x` ([`upgrade_copies`]). A swap never calls it: a running mod is
//!   carried by name alone.
//!
//! A copy the store keeps no version of, or whose bytes carry no record, is no older
//! copy. The vars a module keeps between its own runs ([`super::keep`]) are a running
//! mod's, carried into a new build of it by name ([`crate::carry`]).

use patina_backend::{LinkInput, SavedPart};
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::{UPGRADE_MARK, flat, upgrade_old};
use patina_ir::{BinOp, Function, GlobalId, Inst, Local, MemTy, Module, Operand, UnOp, ValTy};
use patina_sema::{BodyRef, HostPrelude, Ty, UnitSig};

use super::guest::{self, Persist};
use crate::{carry, state};

/// How a generic host keeps what crosses a release of a mod.
#[derive(Clone, Copy, Debug)]
pub enum Releasing<'a> {
    /// Nothing crosses: the host releases no builds over kept state.
    Nothing,
    /// The vars a persist modifier marks, in the host's store (`guest.persist`).
    Store(&'a Persist),
    /// Every var, in each copy's bytes, which the host keeps by unit and handle
    /// (`guest.instances` with `upgrade`).
    Copies,
}

/// The part a host keeps unit `c`'s vars in across a release, when it keeps any:
/// keyed by the unit ([`SavedPart::local_id`]), its members the vars a persist
/// modifier marks (in a store), or every var (in a copy's bytes).
pub fn saved_part(c: &UnitSig, releasing: Releasing<'_>) -> Option<SavedPart> {
    let members: Vec<usize> = match releasing {
        Releasing::Nothing => return None,
        Releasing::Store(_) => (0..c.vars.len()).filter(|&i| c.vars[i].persist).collect(),
        Releasing::Copies => (0..c.vars.len()).collect(),
    };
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

/// A kept var's kind in a copy's bytes, in the core's words for kinds, as the
/// reload check converts them ([`patina_db`]'s `conversion`): `I64`, `F64`, `Bool`,
/// `String`, `EntityRef`, `Option(…)`, `List(…)`, `Record(<struct>)` and
/// `Enum(<enum>)`; a map is `List(Map(…,…))`, its keys and values by their kinds
/// as the copy's codecs carry them, and any other value is `Value(<type>)`, which converts to nothing else.
pub fn copy_kind(ty: Ty, prelude: &HostPrelude) -> String {
    let named = |t: Ty| carry::saved_type(t, prelude).replace(' ', "_");
    match ty {
        Ty::Int | Ty::Moment => "I64".into(),
        t if flat(t) == [ValTy::F64] && !matches!(t, Ty::Host(_)) => "F64".into(),
        Ty::Bool => "Bool".into(),
        Ty::Str | Ty::Text => "String".into(),
        t if t.is_carrier() => "EntityRef".into(),
        Ty::Opt(t) => format!("Option({})", copy_kind(*t, prelude)),
        Ty::List(t) => format!("List({})", copy_kind(*t, prelude)),
        Ty::Map(kv) => format!(
            "List(Map({},{}))",
            copy_kind(kv.0, prelude),
            copy_kind(kv.1, prelude)
        ),
        Ty::Struct(s) => format!("Record({})", s.name),
        Ty::Enum(_) | Ty::Payload(_) => {
            let n = named(ty);
            format!("Enum({})", n.strip_prefix("enum_").unwrap_or(&n))
        }
        t => format!("Value({})", named(t)),
    }
}

/// Whether an `upgrade(old)` on a host that keeps copies reads an older copy's var
/// of type `ty`: a number, a bool or text, which a copy keeps as a plain value. An
/// old field of another type reads as none.
pub fn old_readable(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::Int
            | Ty::Moment
            | Ty::Float
            | Ty::Angle
            | Ty::Time
            | Ty::Distance
            | Ty::Speed
            | Ty::Acceleration
            | Ty::Spin
            | Ty::Rate
            | Ty::Bool
            | Ty::Str
            | Ty::Text
    )
}

/// The key the version unit `c`'s persisted vars were kept at is kept under, in the
/// host's store beside them (`Counter--version`).
pub fn version_key(c: &UnitSig) -> String {
    format!("{}--version", c.name)
}

/// What a build knows of its releases: each unit's version, its upgrade, and how
/// the host keeps what crosses.
pub(super) struct Releases {
    /// Each unit's kept vars' version, by unit: 0 for a unit that keeps none.
    versions: Vec<u16>,
    /// The function each unit's `upgrade(old)` was lowered as, by unit.
    upgrades: Vec<Option<String>>,
    /// Whether the host keeps what crosses in each copy's bytes.
    copies: bool,
}

impl Releases {
    /// The releases of the mod `input` links, on a host that keeps what crosses a
    /// release as `releasing` says.
    pub(super) fn of(input: &LinkInput<'_>, releasing: Releasing<'_>) -> Releases {
        let versions = input
            .units
            .iter()
            .map(|c| saved_part(c, releasing).map_or(0, |p| (input.persist)(&p.local_id)))
            .collect();
        let mut upgrades = vec![None; input.units.len()];
        for (ci, body, lowered) in &input.bodies {
            if matches!(body, BodyRef::Upgrade)
                && saved_part(&input.units[*ci], releasing).is_some()
            {
                upgrades[*ci] = Some(lowered.function.name.clone());
            }
        }
        Releases {
            versions,
            upgrades,
            copies: matches!(releasing, Releasing::Copies),
        }
    }

    /// Each unit's kept vars' version, by unit (0 for none).
    pub(super) fn versions(&self) -> &[u16] {
        &self.versions
    }

    /// The version unit `ci`'s copies record in their bytes: its version, on a host
    /// that keeps what crosses in copies and for a unit that keeps any var.
    pub(super) fn record(&self, ci: usize) -> Option<u16> {
        let v = self.versions.get(ci).copied().unwrap_or(0);
        (self.copies && v > 0).then_some(v)
    }
}

/// Where an upgrade on a host of copies finds the copy the run loaded: the run
/// record's global, and whether a copy's bytes put the mod's paused calls after its
/// vars ([`super::keep`]'s layout).
#[derive(Clone, Copy)]
pub(super) struct CopyAt {
    pub record: GlobalId,
    pub waits: bool,
}

/// `patina.upgrade.old.<Unit>.<name>() -> (there, value)` for each old field an
/// upgrade reads, from the host's store or from the copy the run loaded, and
/// `patina.upgrade.mark(var)`, which a generic host needs nothing of: the vars an
/// upgrade leaves keep what was loaded.
pub(super) fn functions(
    m: &mut Module,
    units: &[UnitSig],
    releasing: Releasing<'_>,
    copy: Option<CopyAt>,
    prelude: &HostPrelude,
) -> Vec<Function> {
    let mut out = Vec::new();
    let mut any = false;
    for c in units.iter().filter(|c| saved_part(c, releasing).is_some()) {
        let Some(up) = &c.upgrade else { continue };
        any = true;
        for (name, ty) in &up.old_fields {
            let mut results = vec![ValTy::I32];
            results.extend(flat(*ty));
            let mut b = FnBuilder::new(upgrade_old(&c.name, name), vec![], results);
            let read = match (releasing, copy) {
                (Releasing::Store(p), _) if *ty == p.ty => {
                    let (there, value) = load(&mut b, m, p, &guest::key(c, name));
                    Some(vec![l(there), l(value)])
                }
                (Releasing::Copies, Some(at)) if old_readable(*ty) => {
                    let ci = units.iter().position(|u| u.name == c.name).unwrap_or(0);
                    Some(old_in_copy(&mut b, at, ci, (name, *ty), prelude))
                }
                // The store keeps one type, a copy plain values: an older field of
                // another was never kept so.
                _ => None,
            };
            b.ret(read.unwrap_or_else(|| none(*ty)));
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

/// An old field no older copy kept: not there, its flat values zero.
fn none(ty: Ty) -> Vec<Operand> {
    std::iter::once(i32c(0))
        .chain(flat(ty).into_iter().map(|t| match t {
            ValTy::I32 => i32c(0),
            ValTy::I64 => i64c(0),
            _ => Operand::F64(0),
        }))
        .collect()
}

/// Old field `name` of type `ty` of unit `ci`, read from the copy the run loaded
/// ([`CopyAt`]): its record of a var of that name, when the record's saved type is
/// `ty`'s ([`carry::saved_type`]). Whether it is there, then its flat values.
fn old_in_copy(
    b: &mut FnBuilder,
    at: CopyAt,
    ci: usize,
    (name, ty): (&str, Ty),
    prelude: &HostPrelude,
) -> Vec<Operand> {
    let [p, n] = super::keep::loaded_state(b, at.record, ci, at.waits);
    let types = std::iter::once(ValTy::I32).chain(flat(ty));
    let out: Vec<Local> = (types.zip(none(ty)))
        .map(|(t, zero)| b.set(t, patina_ir::Expr::Op(zero)))
        .collect();
    let r = state::find_record(b, p, n, carry::key(name));
    let typed = b.bin32(BinOp::GeU, l(r[1]), i32c(8));
    let found = b.bin32(BinOp::Ne, l(r[0]), i32c(0));
    let found = b.bin32(BinOp::And, l(found), l(typed));
    let saved = carry::key(&carry::saved_type(ty, prelude)) as i64;
    b.if_(l(found), |b| {
        let key = b.load(MemTy::I64, l(r[0]), 0);
        let same = b.bin64(BinOp::Eq, l(key), i64c(saved));
        b.if_(l(same), |b| {
            let q = b.bin32(BinOp::Add, l(r[0]), i32c(8));
            let q = b.set(ValTy::I32, patina_ir::Expr::Op(l(q)));
            let vals = state::read_plain(b, ty, q);
            b.assign(out[0], patina_ir::Expr::Op(i32c(1)));
            for (o, v) in out[1..].iter().zip(vals) {
                b.assign(*o, patina_ir::Expr::Op(l(v)));
            }
        });
    });
    out.into_iter().map(l).collect()
}

/// The upgrade export's body, in a run about `handle` whose frames are `ctx` on a
/// host that keeps copies: each unit whose copy the run loaded records a version
/// older than this build's runs its `upgrade(old)`. A copy that records none (one
/// just attached, or never kept) is no older copy.
pub(super) fn upgrade_copies(
    b: &mut FnBuilder,
    (ctx, handle): (Local, &Operand),
    units: &[UnitSig],
    r: &Releases,
    at: CopyAt,
) {
    for ci in 0..units.len() {
        let (Some(function), Some(now)) = (&r.upgrades[ci], r.record(ci)) else {
            continue;
        };
        let [p, n] = super::keep::loaded_state(b, at.record, ci, at.waits);
        let kept = state::recorded_version(b, p, n);
        let some = b.bin64(BinOp::GtS, l(kept), i64c(0));
        let older = b.bin64(BinOp::LtS, l(kept), i64c(i64::from(now)));
        let run = b.bin32(BinOp::And, l(some), l(older));
        b.if_(l(run), |b| {
            b.call_fn(function, vec![l(ctx), handle.clone(), handle.clone()], &[]);
        });
    }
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
        if saved_part(c, Releasing::Store(p)).is_none() {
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
