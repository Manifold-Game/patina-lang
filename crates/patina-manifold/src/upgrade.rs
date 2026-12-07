//! Upgrades on Manifold (O5; live state migration §4, as built: the script host's
//! guest upgrade hooks). A component's `upgrade(old) { … }` becomes one function the
//! engine calls once per saved copy from an older release, in `pure` mode, through
//! the mod's `manifold:ecs/plugin-calls` export: a postcard `UpgradeCall` in (the
//! component's part key, the versions, and the old record's fields by name as
//! `ScalarWire`s), a postcard `UpgradeAnswer` out (`Set`: the vars the upgrade set,
//! by name). The engine pre-fills the new record by its own rules (names, `was`
//! names, safe widening, starting values), so an answer names only what the
//! upgrade set. One function serves every part of the component: the call names
//! the part, and the answer holds only that part's vars. The old fields are every
//! part's the copy saved, merged by name (the engine's E1), so an upgrade carries a
//! var that moved between parts; an enum comes as its case by name
//! (`ScalarWire::Variant`, the engine's E2, for an upgrade declared to read it) and
//! is set by its case's name [O5; versioning-2].
//!
//! While the body runs, a block of memory whose address is a global holds:
//!
//! | Offset | Value |
//! |---|---|
//! | 0 | the address of the "set" flags, one byte per var of the component |
//! | 16 + 16·k | old field k: whether the old copy had it (`i32`), then its value at +8 |

use crate::kinds::ManifoldKinds;
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::{Stored, stored};
use patina_ir::lower::{UPGRADE_MARK, ctx_offset, flat, upgrade_old};
use patina_ir::{
    BinOp, Callee, Export, Expr, Function, GlobalId, Inst, Local, MemTy, Module, Operand, UnOp,
    ValTy, runtime,
};
use patina_sema::{Ty, UnitSig};
use patina_wasm::abi;

use crate::decls::{Part, parts, type_id};
use crate::glue::{Frame, Glue};
use patina_link::codec::{VARINT_WRITE, read_varint, read_varint32};

const SKIP: &str = "patina.upgrade.skip";
const SKIP_AFTER: &str = "patina.upgrade.skip_after";

/// `ScalarWire`'s cases, as the host's payload numbers them.
const W_U64: i32 = 0;
const W_I64: i32 = 1;
const W_F64: i32 = 2;
const W_BOOL: i32 = 3;
const W_STR: i32 = 4;
const W_LIST: i32 = 5;
const W_OPTION: i32 = 6;
const W_RECORD: i32 = 7;
const W_VARIANT: i32 = 9;

/// A component with an `upgrade`, or whose older releases saved an optional of a
/// niche by its value alone ([`Self::carries`]), ready to link.
pub struct Upgrade<'a> {
    pub component: usize,
    pub sig: &'a UnitSig,
    /// The build's prelude: an enum's cases, a released one's too [versioning-2].
    pub prelude: &'a patina_sema::HostPrelude,
    /// Whether the component writes `upgrade(old)`, whose body runs.
    pub written: bool,
    /// Each optional of a niche a screen reads ([`crate::decls::tagged_niche`]),
    /// which this build declares as the engine's `Option` where an older release
    /// saved it by its value, 0 for none: the saved field's name and the var's
    /// index. The engine carries a saved value as `Some` of it, so the upgrade
    /// answers a saved 0 with `None`; a value it leaves as the engine carried it
    /// [R9-4; round 10's integration].
    pub carries: &'a [(String, usize)],
}

impl Upgrade<'_> {
    /// Whether the upgrade's body reads an old enum var, so it is declared to read
    /// `Variant` (`UpgradeDecl.wire`, the engine's E2). Any other is declared as
    /// before and given an enum as `Other`, which reads as missing [O5; versioning-2].
    pub fn reads_enums(&self) -> bool {
        self.written
            && self.sig.upgrade.as_ref().is_some_and(|u| {
                u.old_fields
                    .iter()
                    .any(|(n, t)| matches!(t, Ty::Enum(_)) && u.reads.contains(n))
            })
    }

    /// Enum `e`'s cases, each as data and its length.
    fn cases(&self, m: &mut Module, e: u16) -> Vec<(patina_ir::DataId, i32)> {
        self.prelude.enums[e as usize]
            .cases
            .iter()
            .map(|c| (m.data(c.as_bytes().to_vec()), c.len() as i32))
            .collect()
    }
}

/// The id the engine calls a component's upgrade by: the function id of
/// `<mod>::<Component>.upgrade` (`manifold_mod_types::calls::function_id`).
/// The parts of `c` an upgrade answers for: an item's are its item
/// components (R12.1), anything else's its entity parts.
pub fn upgrade_parts(c: &UnitSig) -> Vec<Part> {
    if c.is_item() {
        crate::item_kinds::item_parts(c)
    } else {
        parts(c)
    }
}

/// The optionals of a niche part `part` of `c` declares as the engine's `Option`
/// (a part a screen reads, [`crate::decls::Part::in_cells`]) that a release of the
/// part older than `version` in `ledger` saved by its value alone (a kind that
/// isn't an `Option`, or a row from before kinds were kept): each saved field's
/// name (the var's, or an old name it was) and the var's index [R9-4].
pub fn niche_carries(
    c: &UnitSig,
    part: &Part,
    ledger: &patina_backend::ShapeLedger,
    version: u16,
) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    if part.settings {
        return out;
    }
    for &i in &part.vars {
        let (name, ty, _) = part.member(c, i);
        if !(part.in_cells(ty) && crate::decls::tagged_niche(ty)) {
            continue;
        }
        let names: Vec<&str> = std::iter::once(name)
            .chain(c.vars[i].was.iter().map(String::as_str))
            .collect();
        for (pv, shape) in ledger.rows(&part.local_id) {
            if pv >= version {
                continue;
            }
            let kinds = ledger.kinds_of(&part.local_id, pv);
            for (k, field) in shape.split(',').filter(|f| !f.is_empty()).enumerate() {
                let Some((n, _)) = field.split_once(':') else {
                    continue;
                };
                let by_value = kinds
                    .and_then(|ks| ks.split(';').nth(k))
                    .is_none_or(|kind| !kind.starts_with("Option"));
                if names.contains(&n) && by_value && !out.iter().any(|(o, _)| o == n) {
                    out.push((n.to_string(), i));
                }
            }
        }
    }
    out
}

pub fn function_id(mod_id: &str, component: &str) -> u64 {
    type_id(&function_name(mod_id, component))
}

pub fn function_name(mod_id: &str, component: &str) -> String {
    format!("{mod_id}::{component}.upgrade")
}

fn entry_name(component: &str) -> String {
    format!("patina.upgrade.{component}")
}

/// What a value of type `ty` is in a `ScalarWire`, if an upgrade can read or set it.
fn wire_of(ty: Ty) -> Option<i32> {
    match ty {
        Ty::Int => Some(W_I64),
        Ty::Float | Ty::Time | Ty::Angle | Ty::Distance => Some(W_F64),
        Ty::Bool => Some(W_BOOL),
        Ty::Str | Ty::Text => Some(W_STR),
        _ => None,
    }
}

/// Zero `n` bytes at `p` (`n` a multiple of 8).
fn zero(b: &mut FnBuilder, p: Local, n: u32) {
    for k in 0..n.div_ceil(8) {
        b.store(MemTy::I64, l(p), k * 8, i64c(0));
    }
}

impl Glue<'_> {
    /// Every function the mod's upgrades need, and the `plugin-calls` export that
    /// reaches them.
    pub fn upgrades(
        &self,
        m: &mut Module,
        state: GlobalId,
        frames: &[Frame<'_>],
        ups: &[Upgrade<'_>],
    ) -> Result<(), String> {
        m.functions.push(mark(state));
        m.functions.extend(skips());
        for u in ups {
            for f in self.old_getters(state, u) {
                m.functions.push(f);
            }
            let f = self.upgrade_entry(m, state, frames, u)?;
            m.functions.push(f);
        }
        Ok(())
    }

    /// `patina.upgrade.old.<C>.<name>() -> (there, value…)`.
    fn old_getters(&self, state: GlobalId, u: &Upgrade<'_>) -> Vec<Function> {
        let mut out = Vec::new();
        let Some(up) = u.sig.upgrade.as_ref().filter(|_| u.written) else {
            return out;
        };
        let olds = &up.old_fields;
        for (k, (name, ty)) in olds.iter().enumerate() {
            let mut results = vec![ValTy::I32];
            results.extend(flat(*ty));
            let mut b = FnBuilder::new(upgrade_old(&u.sig.name, name), vec![], results);
            let s = b.set(ValTy::I32, Expr::Op(Operand::Global(state)));
            let at = 16 + 16 * k as u32;
            let there = b.load(MemTy::I32, l(s), at);
            let vals: Vec<Operand> = match stored(*ty) {
                Stored::I64 => vec![l(b.load(MemTy::I64, l(s), at + 8))],
                Stored::F64 => vec![l(b.load(MemTy::F64, l(s), at + 8))],
                Stored::I32 => vec![l(b.load(MemTy::I32, l(s), at + 8))],
                Stored::Bytes => vec![
                    l(b.load(MemTy::I32, l(s), at + 8)),
                    l(b.load(MemTy::I32, l(s), at + 12)),
                ],
                // The shape ledger keeps plain types only: an older copy's record is
                // not read.
                Stored::Cells(_) => patina_ir::lower::none_of(*ty),
            };
            let mut ret = vec![l(there)];
            ret.extend(vals);
            b.ret(ret);
            out.push(b.finish());
        }
        out
    }

    /// `patina.upgrade.<C>(args, len) -> (answer, len)`: decode the `UpgradeCall`,
    /// run the body over a frame of starting values, encode the `UpgradeAnswer`.
    fn upgrade_entry(
        &self,
        m: &mut Module,
        state: GlobalId,
        frames: &[Frame<'_>],
        u: &Upgrade<'_>,
    ) -> Result<Function, String> {
        let c = u.sig;
        // The old fields the written upgrade reads; none for one that only carries.
        let olds: &[(String, Ty)] = match c.upgrade.as_ref().filter(|_| u.written) {
            Some(up) => &up.old_fields,
            None => &[],
        };
        let fr = &frames[u.component];
        let mut b = FnBuilder::new(
            entry_name(&c.name),
            vec![ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let (args, _len) = (b.param(0), b.param(1));
        // The state block and the "set" flags.
        let nold = olds.len() as u32;
        let s = Self::alloc(&mut b, 16 + 16 * nold, 8);
        zero(&mut b, s, 16 + 16 * nold);
        let nvars = c.vars.len() as u32;
        let marks = Self::alloc(&mut b, nvars.max(1).next_multiple_of(8), 8);
        zero(&mut b, marks, nvars.max(1).next_multiple_of(8));
        // Which carried optionals were saved as 0, none [R9-4].
        let nones = Self::alloc(&mut b, nvars.max(1).next_multiple_of(8), 8);
        zero(&mut b, nones, nvars.max(1).next_multiple_of(8));
        b.store(MemTy::I32, l(s), 0, l(marks));
        b.emit(Inst::SetGlobal(state, l(s)));

        // UpgradeCall { component, from_version, to_version, old: [(name, wire)] }
        let p = b.set(ValTy::I32, Expr::Op(l(args)));
        let clen = read_varint32(&mut b, p);
        let cptr = b.set(ValTy::I32, Expr::Op(l(p)));
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(clen)));
        read_varint(&mut b, p);
        read_varint(&mut b, p);
        let n = read_varint32(&mut b, p);
        let names: Vec<(patina_ir::DataId, i32)> = olds
            .iter()
            .map(|(name, _)| (m.data(name.as_bytes().to_vec()), name.len() as i32))
            .collect();
        // An old enum's cases, as the release saved them [versioning-2].
        let old_cases: Vec<Option<Vec<(patina_ir::DataId, i32)>>> = olds
            .iter()
            .map(|(_, ty)| match ty {
                Ty::Enum(e) => Some(u.cases(m, *e)),
                _ => None,
            })
            .collect();
        // Each carried optional's saved name, and its var [R9-4].
        let carried: Vec<(patina_ir::DataId, i32, u32)> = u
            .carries
            .iter()
            .map(|(old, vi)| {
                (
                    m.data(old.as_bytes().to_vec()),
                    old.len() as i32,
                    *vi as u32,
                )
            })
            .collect();
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            let nlen = read_varint32(b, p);
            let nptr = b.set(ValTy::I32, Expr::Op(l(p)));
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(nlen)));
            let tag = read_varint32(b, p);
            let taken = b.set(ValTy::I32, Expr::Op(i32c(0)));
            // An optional of a niche saved by its value: a 0 is none. Read ahead
            // of the field, which the written upgrade may read too or is passed over.
            for &(d, dlen, vi) in &carried {
                let same = b.call_fn(
                    runtime::STR_EQ,
                    vec![l(nptr), l(nlen), Operand::Data(d), i32c(dlen)],
                    &[ValTy::I32],
                )[0];
                let a = b.bin32(BinOp::Eq, l(tag), i32c(W_I64));
                let z = b.bin32(BinOp::Eq, l(tag), i32c(W_U64));
                let int = b.bin32(BinOp::Or, l(a), l(z));
                let both = b.bin32(BinOp::And, l(same), l(int));
                b.if_(l(both), |b| {
                    let ahead = b.set(ValTy::I32, Expr::Op(l(p)));
                    let v = read_varint(b, ahead);
                    let none = b.un(UnOp::Eqz, ValTy::I64, l(v));
                    b.store(MemTy::U8, l(nones), vi, l(none));
                });
            }
            for (k, (_, ty)) in olds.iter().enumerate() {
                // An enum: its case by name (`Variant`, or `Str` for a case with no
                // values), then the case's values, passed over; a case the release
                // didn't have reads as missing [O5; versioning-2].
                if let Some(cases) = &old_cases[k] {
                    let (d, dlen) = names[k];
                    let same = b.call_fn(
                        runtime::STR_EQ,
                        vec![l(nptr), l(nlen), Operand::Data(d), i32c(dlen)],
                        &[ValTy::I32],
                    )[0];
                    let variant = b.bin32(BinOp::Eq, l(tag), i32c(W_VARIANT));
                    let string = b.bin32(BinOp::Eq, l(tag), i32c(W_STR));
                    let either = b.bin32(BinOp::Or, l(variant), l(string));
                    let both = b.bin32(BinOp::And, l(same), l(either));
                    let at = 16 + 16 * k as u32;
                    b.if_(l(both), |b| {
                        b.assign(taken, Expr::Op(i32c(1)));
                        let cl = read_varint32(b, p);
                        let cp = b.set(ValTy::I32, Expr::Op(l(p)));
                        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(cl)));
                        b.if_(l(variant), |b| {
                            let nf = read_varint32(b, p);
                            b.loop_(|b| {
                                let done = b.bin32(BinOp::LeS, l(nf), i32c(0));
                                b.emit(Inst::BrIf(l(done), 1));
                                b.assign(nf, Expr::Bin(BinOp::Sub, ValTy::I32, l(nf), i32c(1)));
                                let fl = read_varint32(b, p);
                                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(fl)));
                                let r = b.call_fn(SKIP, vec![l(p)], &[ValTy::I32])[0];
                                b.assign(p, Expr::Op(l(r)));
                                b.emit(Inst::Br(0));
                            });
                        });
                        for (ci, (cd, clen)) in cases.iter().enumerate() {
                            let is = b.call_fn(
                                runtime::STR_EQ,
                                vec![l(cp), l(cl), Operand::Data(*cd), i32c(*clen)],
                                &[ValTy::I32],
                            )[0];
                            b.if_(l(is), |b| {
                                b.store(MemTy::I32, l(s), at, i32c(1));
                                b.store(MemTy::I32, l(s), at + 8, i32c(ci as i32));
                            });
                        }
                    });
                    continue;
                }
                let Some(want) = wire_of(*ty) else { continue };
                let (d, dlen) = names[k];
                let same = b.call_fn(
                    runtime::STR_EQ,
                    vec![l(nptr), l(nlen), Operand::Data(d), i32c(dlen)],
                    &[ValTy::I32],
                )[0];
                let fits = if want == W_I64 {
                    // An int may come as either integer case.
                    let a = b.bin32(BinOp::Eq, l(tag), i32c(W_I64));
                    let z = b.bin32(BinOp::Eq, l(tag), i32c(W_U64));
                    b.bin32(BinOp::Or, l(a), l(z))
                } else {
                    b.bin32(BinOp::Eq, l(tag), i32c(want))
                };
                let both = b.bin32(BinOp::And, l(same), l(fits));
                let at = 16 + 16 * k as u32;
                b.if_(l(both), |b| {
                    b.assign(taken, Expr::Op(i32c(1)));
                    b.store(MemTy::I32, l(s), at, i32c(1));
                    match want {
                        W_I64 => {
                            let v = read_varint(b, p);
                            let signed = b.bin32(BinOp::Eq, l(tag), i32c(W_I64));
                            let out = b.set(ValTy::I64, Expr::Op(l(v)));
                            b.if_(l(signed), |b| {
                                // zigzag: (v >> 1) ^ -(v & 1)
                                let half = b.bin64(BinOp::ShrU, l(v), i64c(1));
                                let low = b.bin64(BinOp::And, l(v), i64c(1));
                                let neg = b.bin64(BinOp::Sub, i64c(0), l(low));
                                b.assign(out, Expr::Bin(BinOp::Xor, ValTy::I64, l(half), l(neg)));
                            });
                            b.store(MemTy::I64, l(s), at + 8, l(out));
                        }
                        W_F64 => {
                            let v = b.load(MemTy::F64, l(p), 0);
                            b.store(MemTy::F64, l(s), at + 8, l(v));
                            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(8)));
                        }
                        W_BOOL => {
                            let v = b.load(MemTy::U8, l(p), 0);
                            b.store(MemTy::I32, l(s), at + 8, l(v));
                            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
                        }
                        _ => {
                            let slen = read_varint32(b, p);
                            b.store(MemTy::I32, l(s), at + 8, l(p));
                            b.store(MemTy::I32, l(s), at + 12, l(slen));
                            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(slen)));
                        }
                    }
                });
            }
            let skip = b.un(UnOp::Eqz, ValTy::I32, l(taken));
            b.if_(l(skip), |b| {
                let r = b.call_fn(SKIP_AFTER, vec![l(tag), l(p)], &[ValTy::I32])[0];
                b.assign(p, Expr::Op(l(r)));
            });
            b.emit(Inst::Br(0));
        });

        // A frame of starting values (settings read their defaults: an upgrade has
        // no world), then the body. The table and the frame come zeroed from where
        // every run's do (`frames`), and the values from the one definition of a
        // starting value (`start`).
        let ctx = b.call_fn(crate::frames::TABLE, vec![i64c(0), i32c(0)], &[ValTy::I32])[0];
        let frame = b.call_fn(
            patina_link::frames::NEW,
            vec![i32c(fr.layout.size.max(8) as i32)],
            &[ValTy::I32],
        )[0];
        let text = self.text_form();
        for (i, var) in c.vars.iter().enumerate() {
            patina_link::start::store(
                &mut b,
                m,
                frame,
                fr.layout.var(i).offset,
                var.ty,
                &var.init,
                text.as_ref(),
            )?;
        }
        for (i, st) in c.settings.iter().enumerate() {
            patina_link::start::store(
                &mut b,
                m,
                frame,
                fr.layout.setting(i).offset,
                st.ty,
                &st.init,
                text.as_ref(),
            )?;
        }
        b.store(MemTy::I32, l(ctx), ctx_offset(u.component as u16), l(frame));
        if u.written {
            b.call_fn(
                &format!("{}.upgrade", c.name),
                vec![l(ctx), i64c(0), i64c(0)],
                &[],
            );
        }

        // UpgradeAnswer::Set([(name, wire)]): the vars of the part the call names
        // that the upgrade set.
        let mut room: u32 = 16;
        for v in &c.vars {
            room += v.name.len() as u32 + 24;
            // An enum's case, by its name [versioning-2].
            if let Ty::Enum(e) = v.ty {
                let longest = u.prelude.enums[e as usize]
                    .cases
                    .iter()
                    .map(String::len)
                    .max();
                room += longest.unwrap_or(0) as u32;
            }
        }
        let extra = b.set(ValTy::I32, Expr::Op(i32c(room as i32)));
        for (i, v) in c.vars.iter().enumerate() {
            if wire_of(v.ty) == Some(W_STR) {
                let sl = b.load(MemTy::I32, l(frame), fr.layout.var(i).offset + 4);
                b.assign(extra, Expr::Bin(BinOp::Add, ValTy::I32, l(extra), l(sl)));
            }
        }
        let buf = b.call_fn(runtime::ALLOC, vec![l(extra), i32c(1)], &[ValTy::I32])[0];
        let q = b.set(ValTy::I32, Expr::Op(l(buf)));
        let w = |b: &mut FnBuilder, v: Operand| {
            let next = b.call_fn(VARINT_WRITE, vec![l(q), v], &[ValTy::I32])[0];
            b.assign(q, Expr::Op(l(next)));
        };
        w(&mut b, i64c(0));
        // The count goes in one byte: a component has fewer than 128 vars.
        let count_at = b.set(ValTy::I32, Expr::Op(l(q)));
        b.store(MemTy::U8, l(q), 0, i32c(0));
        b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(1)));
        let count = b.set(ValTy::I32, Expr::Op(i32c(0)));
        for part in upgrade_parts(c)
            .iter()
            .filter(|p| !p.settings && !p.vars.is_empty())
        {
            let key = part.key(self.key_ns);
            let kd = m.data(key.as_bytes().to_vec());
            let is = b.call_fn(
                runtime::STR_EQ,
                vec![l(cptr), l(clen), Operand::Data(kd), i32c(key.len() as i32)],
                &[ValTy::I32],
            )[0];
            b.if_(l(is), |b| {
                for &vi in &part.vars {
                    let v = &c.vars[vi];
                    // A carried optional saved as 0: `None` [R9-4].
                    if u.carries.iter().any(|(_, i)| *i == vi) {
                        let none = b.load(MemTy::U8, l(nones), vi as u32);
                        let nd = m.data(v.name.as_bytes().to_vec());
                        b.if_(l(none), |b| {
                            b.assign(count, Expr::Bin(BinOp::Add, ValTy::I32, l(count), i32c(1)));
                            w(b, i64c(v.name.len() as i64));
                            b.emit(Inst::Copy {
                                dst: l(q),
                                src: Operand::Data(nd),
                                len: i32c(v.name.len() as i32),
                            });
                            b.assign(
                                q,
                                Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(v.name.len() as i32)),
                            );
                            w(b, i64c(i64::from(W_OPTION)));
                            b.store(MemTy::U8, l(q), 0, i32c(0));
                            b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(1)));
                        });
                        continue;
                    }
                    // An enum: the case's name, as a `Str` (the engine sets a case
                    // with no values by its name) [O5; versioning-2].
                    if let Ty::Enum(e) = v.ty {
                        let cases = u.cases(m, e);
                        let set = b.load(MemTy::U8, l(marks), vi as u32);
                        let nd = m.data(v.name.as_bytes().to_vec());
                        let off = fr.layout.var(vi).offset;
                        b.if_(l(set), |b| {
                            b.assign(count, Expr::Bin(BinOp::Add, ValTy::I32, l(count), i32c(1)));
                            w(b, i64c(v.name.len() as i64));
                            b.emit(Inst::Copy {
                                dst: l(q),
                                src: Operand::Data(nd),
                                len: i32c(v.name.len() as i32),
                            });
                            b.assign(
                                q,
                                Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(v.name.len() as i32)),
                            );
                            w(b, i64c(i64::from(W_STR)));
                            let x = b.load(MemTy::I32, l(frame), off);
                            for (ci, (cd, clen)) in cases.iter().enumerate() {
                                let is = b.bin32(BinOp::Eq, l(x), i32c(ci as i32));
                                b.if_(l(is), |b| {
                                    w(b, i64c(i64::from(*clen)));
                                    b.emit(Inst::Copy {
                                        dst: l(q),
                                        src: Operand::Data(*cd),
                                        len: i32c(*clen),
                                    });
                                    b.assign(
                                        q,
                                        Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(*clen)),
                                    );
                                });
                            }
                        });
                        continue;
                    }
                    let Some(wire) = wire_of(v.ty) else { continue };
                    let set = b.load(MemTy::U8, l(marks), vi as u32);
                    let nd = m.data(v.name.as_bytes().to_vec());
                    let off = fr.layout.var(vi).offset;
                    b.if_(l(set), |b| {
                        b.assign(count, Expr::Bin(BinOp::Add, ValTy::I32, l(count), i32c(1)));
                        w(b, i64c(v.name.len() as i64));
                        b.emit(Inst::Copy {
                            dst: l(q),
                            src: Operand::Data(nd),
                            len: i32c(v.name.len() as i32),
                        });
                        b.assign(
                            q,
                            Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(v.name.len() as i32)),
                        );
                        w(b, i64c(i64::from(wire)));
                        match wire {
                            W_I64 => {
                                let x = b.load(MemTy::I64, l(frame), off);
                                let dbl = b.bin64(BinOp::Shl, l(x), i64c(1));
                                let sign = b.bin64(BinOp::ShrS, l(x), i64c(63));
                                let zz = b.bin64(BinOp::Xor, l(dbl), l(sign));
                                w(b, l(zz));
                            }
                            W_F64 => {
                                let x = b.load(MemTy::F64, l(frame), off);
                                b.store(MemTy::F64, l(q), 0, l(x));
                                b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(8)));
                            }
                            W_BOOL => {
                                let x = b.load(MemTy::I32, l(frame), off);
                                let nz = b.bin32(BinOp::Ne, l(x), i32c(0));
                                b.store(MemTy::U8, l(q), 0, l(nz));
                                b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(1)));
                            }
                            _ => {
                                let sp = b.load(MemTy::I32, l(frame), off);
                                let sl = b.load(MemTy::I32, l(frame), off + 4);
                                let sl64 = b.un(UnOp::ExtendU, ValTy::I32, l(sl));
                                w(b, l(sl64));
                                b.emit(Inst::Copy {
                                    dst: l(q),
                                    src: l(sp),
                                    len: l(sl),
                                });
                                b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), l(sl)));
                            }
                        }
                    });
                }
            });
        }
        b.store(MemTy::U8, l(count_at), 0, l(count));
        let total = b.bin32(BinOp::Sub, l(q), l(buf));
        b.ret(vec![l(buf), l(total)]);
        Ok(b.finish())
    }

    /// `manifold:ecs/plugin-calls#call`: the engine's call of a declared function:
    /// an upgrade [O5], a predicted handler [P2], a motion's step [P4], or a
    /// function one of the mod's components offers for a trait, which the host
    /// runs for another mod's call [X3].
    #[allow(clippy::too_many_arguments)]
    pub fn calls_export(
        &self,
        m: &mut Module,
        ups: &[Upgrade<'_>],
        predicted: &[(u64, String)],
        answering: &[(u64, String)],
        offered: &[(u64, String)],
        failing: &std::collections::BTreeSet<String>,
        hooks: &[(u64, String)],
    ) -> Result<(), String> {
        let v = &self.resolved.version;
        let iface = format!("manifold:ecs/plugin-calls@{v}");
        let sig = abi::export_sig(self.types.resolve, &iface, "call")?;
        if sig.params.len() != 10 {
            return Err(format!(
                "plugin-calls.call takes {} flat parameters here, not the 10 this compiler knows",
                sig.params.len()
            ));
        }
        let mut b = FnBuilder::new(
            "patina.export.call",
            sig.params.clone(),
            sig.results.clone(),
        );
        let (handle, function, args, len) = (b.param(0), b.param(7), b.param(8), b.param(9));
        let out = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let out_len = b.set(ValTy::I32, Expr::Op(i32c(0)));
        // One arm a function, and the call leaves at the arm that is its own: a
        // call from another mod does not pay for every function the mod has.
        let found = b.set(ValTy::I32, Expr::Op(i32c(1)));
        // A function that can fail answers a failure with its length marked
        // ([`crate::xcalls::FAILED_BIT`]): the reply says `failed` [crossmod-1].
        // Only a mod that offers one carries the test.
        let marked = (!failing.is_empty()).then(|| b.set(ValTy::I32, Expr::Op(i32c(0))));
        let entity = b.param(5);
        b.block_(|b| {
            for u in ups {
                let id = function_id(self.mod_id, &u.sig.name) as i64;
                let is = b.bin64(BinOp::Eq, l(function), i64c(id));
                b.if_(l(is), |b| {
                    let r = b.call_fn(
                        &entry_name(&u.sig.name),
                        vec![l(args), l(len)],
                        &[ValTy::I32, ValTy::I32],
                    );
                    b.assign(out, Expr::Op(l(r[0])));
                    b.assign(out_len, Expr::Op(l(r[1])));
                    b.emit(Inst::Br(1));
                });
            }
            // An offered function is called on an entity's component: the target's
            // entity is the call's (its component is the one the offer names).
            for (id, entry) in offered {
                let is = b.bin64(BinOp::Eq, l(function), i64c(*id as i64));
                b.if_(l(is), |b| {
                    let r = b.call_fn(
                        entry,
                        vec![l(handle), l(entity), l(args), l(len)],
                        &[ValTy::I32, ValTy::I32],
                    );
                    b.assign(out, Expr::Op(l(r[0])));
                    match marked.filter(|_| failing.contains(entry)) {
                        Some(marked) => {
                            let failed = b.bin32(BinOp::LtS, l(r[1]), i32c(0));
                            b.assign(marked, Expr::Op(l(failed)));
                            b.assign(
                                out_len,
                                Expr::Bin(BinOp::And, ValTy::I32, l(r[1]), i32c(i32::MAX)),
                            );
                        }
                        None => b.assign(out_len, Expr::Op(l(r[1]))),
                    }
                    b.emit(Inst::Br(1));
                });
            }
            // A motion's step answers its `MotionStepAnswer` [P4].
            for (id, entry) in answering {
                let is = b.bin64(BinOp::Eq, l(function), i64c(*id as i64));
                b.if_(l(is), |b| {
                    let r = b.call_fn(entry, vec![l(args), l(len)], &[ValTy::I32, ValTy::I32]);
                    b.assign(out, Expr::Op(l(r[0])));
                    b.assign(out_len, Expr::Op(l(r[1])));
                    b.emit(Inst::Br(1));
                });
            }
            // A brain hook answers its `HookAnswerWire` [H2].
            for (id, entry) in hooks {
                let is = b.bin64(BinOp::Eq, l(function), i64c(*id as i64));
                b.if_(l(is), |b| {
                    let r = b.call_fn(
                        entry,
                        vec![l(handle), l(args), l(len)],
                        &[ValTy::I32, ValTy::I32],
                    );
                    b.assign(out, Expr::Op(l(r[0])));
                    b.assign(out_len, Expr::Op(l(r[1])));
                    b.emit(Inst::Br(1));
                });
            }
            // A predicted handler answers nothing; a failure is a trap, which fails
            // the run on the machine that ran it.
            for (id, entry) in predicted {
                let is = b.bin64(BinOp::Eq, l(function), i64c(*id as i64));
                b.if_(l(is), |b| {
                    b.call_fn(entry, vec![l(handle), l(args), l(len)], &[]);
                    b.emit(Inst::Br(1));
                });
            }
            // No arm was the function's.
            b.assign(found, Expr::Op(i32c(0)));
        });
        // The bundle is lent for the call: give the borrow back before returning.
        let bundle_if = format!("manifold:ecs/resource-bundle@{v}");
        let drop = patina_ir::Import {
            module: bundle_if,
            name: "[resource-drop]resource-bundle-handle".into(),
            params: vec![ValTy::I32],
            results: vec![],
        };
        m.import(drop.clone());
        b.emit(Inst::Call {
            callee: Callee::Import {
                module: drop.module,
                name: drop.name,
            },
            args: vec![l(handle)],
            results: vec![],
        });
        // reply: returned(list<u8>) | failed(list<u8>), an unknown function failing.
        // In one fixed place: the host reads it as the call returns.
        let rp = Self::answer_area(m, 16);
        let failed = b.un(UnOp::Eqz, ValTy::I32, l(found));
        if let Some(marked) = marked {
            b.assign(
                failed,
                Expr::Bin(BinOp::Or, ValTy::I32, l(failed), l(marked)),
            );
        }
        b.store(MemTy::U8, rp.clone(), 0, l(failed));
        b.store(MemTy::I32, rp.clone(), 4, l(out));
        b.store(MemTy::I32, rp.clone(), 8, l(out_len));
        b.ret(vec![rp]);
        let name = sig.module.clone();
        let f = b.finish();
        m.exports.push(Export {
            name: name.clone(),
            func: f.name.clone(),
        });
        m.exports.push(Export {
            name: format!("cabi_post_{name}"),
            func: crate::glue::POST.into(),
        });
        m.functions.push(f);
        Ok(())
    }
}

/// `patina.upgrade.mark(var)`: the upgrade set component var `var`.
fn mark(state: GlobalId) -> Function {
    let mut b = FnBuilder::new(UPGRADE_MARK, vec![ValTy::I32], vec![]);
    let s = b.set(ValTy::I32, Expr::Op(Operand::Global(state)));
    let marks = b.load(MemTy::I32, l(s), 0);
    let at = b.bin32(BinOp::Add, l(marks), l(b.param(0)));
    b.store(MemTy::U8, l(at), 0, i32c(1));
    b.ret(vec![]);
    b.finish()
}

/// `skip(p) -> p` and `skip_after(tag, p) -> p`: past one `ScalarWire`.
fn skips() -> Vec<Function> {
    let mut b = FnBuilder::new(SKIP, vec![ValTy::I32], vec![ValTy::I32]);
    let p = b.set(ValTy::I32, Expr::Op(l(b.param(0))));
    let tag = read_varint32(&mut b, p);
    let r = b.call_fn(SKIP_AFTER, vec![l(tag), l(p)], &[ValTy::I32])[0];
    b.ret(vec![l(r)]);
    let skip = b.finish();

    let mut b = FnBuilder::new(SKIP_AFTER, vec![ValTy::I32, ValTy::I32], vec![ValTy::I32]);
    let tag = b.param(0);
    let p = b.set(ValTy::I32, Expr::Op(l(b.param(1))));
    let is = |b: &mut FnBuilder, t: i32| b.bin32(BinOp::Eq, l(tag), i32c(t));
    let int = {
        let a = is(&mut b, W_U64);
        let c = is(&mut b, W_I64);
        b.bin32(BinOp::Or, l(a), l(c))
    };
    b.if_(l(int), |b| {
        read_varint(b, p);
    });
    let f = is(&mut b, W_F64);
    b.if_(l(f), |b| {
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(8)))
    });
    let bo = is(&mut b, W_BOOL);
    b.if_(l(bo), |b| {
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)))
    });
    let st = is(&mut b, W_STR);
    b.if_(l(st), |b| {
        let n = read_varint32(b, p);
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
    });
    let list = is(&mut b, W_LIST);
    b.if_(l(list), |b| {
        let n = read_varint32(b, p);
        b.loop_(|b| {
            let done = b.bin32(BinOp::LeS, l(n), i32c(0));
            b.emit(Inst::BrIf(l(done), 1));
            b.assign(n, Expr::Bin(BinOp::Sub, ValTy::I32, l(n), i32c(1)));
            let r = b.call_fn(SKIP, vec![l(p)], &[ValTy::I32])[0];
            b.assign(p, Expr::Op(l(r)));
            b.emit(Inst::Br(0));
        });
    });
    let opt = is(&mut b, W_OPTION);
    b.if_(l(opt), |b| {
        let some = b.load(MemTy::U8, l(p), 0);
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
        b.if_(l(some), |b| {
            let r = b.call_fn(SKIP, vec![l(p)], &[ValTy::I32])[0];
            b.assign(p, Expr::Op(l(r)));
        });
    });
    // An enum's case (the engine's E2): its name, then its values by name.
    let variant = is(&mut b, W_VARIANT);
    b.if_(l(variant), |b| {
        let cl = read_varint32(b, p);
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(cl)));
        let n = read_varint32(b, p);
        b.loop_(|b| {
            let done = b.bin32(BinOp::LeS, l(n), i32c(0));
            b.emit(Inst::BrIf(l(done), 1));
            b.assign(n, Expr::Bin(BinOp::Sub, ValTy::I32, l(n), i32c(1)));
            let k = read_varint32(b, p);
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(k)));
            let r = b.call_fn(SKIP, vec![l(p)], &[ValTy::I32])[0];
            b.assign(p, Expr::Op(l(r)));
            b.emit(Inst::Br(0));
        });
    });
    let rec = is(&mut b, W_RECORD);
    b.if_(l(rec), |b| {
        let n = read_varint32(b, p);
        b.loop_(|b| {
            let done = b.bin32(BinOp::LeS, l(n), i32c(0));
            b.emit(Inst::BrIf(l(done), 1));
            b.assign(n, Expr::Bin(BinOp::Sub, ValTy::I32, l(n), i32c(1)));
            let k = read_varint32(b, p);
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(k)));
            let r = b.call_fn(SKIP, vec![l(p)], &[ValTy::I32])[0];
            b.assign(p, Expr::Op(l(r)));
            b.emit(Inst::Br(0));
        });
    });
    b.ret(vec![l(p)]);
    vec![skip, b.finish()]
}
