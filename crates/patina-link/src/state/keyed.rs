//! Structs and enums in saved state, by their parts' names: what lets another build
//! read a struct field by field and an enum by its case names ([`crate::carry`]),
//! and what a list or a map holds item by item.
//!
//! - A **struct** is a length (`u32`) and a record for each field, as a unit's vars
//!   are: the key of the field's name, the length of the rest, the key of the
//!   field's saved type ([`carry::saved_type`]) and its value.
//! - An **enum** is the key of its case's name (`u64`), then the case's values as
//!   a struct's fields are: none, a length of 0, when its cases carry none. So a
//!   case given values, or an enum given a case that carries some, reads the
//!   values it was saved with by name.
//! - An **optional** one of these is a byte that says whether it is there, then
//!   the value.
//! - A **list** of one of these is its count (a varint), then each item so; a
//!   **map** whose keys or values are one is its count, then each entry's key and
//!   value, each so when it is one and in the cell format when not ([`rows`]).
//!
//! A field's value is written as the cell codecs write it ([`crate::codec`]), or as
//! here when it is kept by its parts' names itself.
//!
//! A value is read into the cells of a frame from cell `k` of the slot at `offset`,
//! as the cell codecs read one: a var's struct or enum is laid out so. A list's or a
//! map's item is read the same way into its row, with a flag that says it was lost:
//! a part with nothing to carry and no default (a field new to the build, or saved as
//! a type it can't take, or a case the enum lost) has no starting value in a row, so
//! the item drops out of its list or map, as an entity that is gone does.

mod rows;

pub use rows::{decode_var, encode_var, size_var};

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::SLOT;
use patina_ir::{BinOp, Inst, Local, MemTy, UnOp, ValTy, runtime};
use patina_sema::items::Const;
use patina_sema::{HostPrelude, Ty};

use super::{FIND, RECORD_HEAD};
use crate::carry::{self, Carry};
use crate::codec::{advance, cells_size, decode_cells, encode_cells, read_varint};

/// Whether a value of `ty` is kept by its parts' names: a struct, an enum, an
/// enum whose cases carry values, an optional one, a list of one, and a map whose
/// keys or values are one.
pub fn keyed(ty: Ty) -> bool {
    match ty {
        Ty::Struct(_) | Ty::Enum(_) | Ty::Payload(_) => true,
        Ty::Opt(t) | Ty::List(t) => keyed(*t),
        Ty::Map(kv) => keyed(kv.0) || keyed(kv.1),
        _ => false,
    }
}

/// Whether an optional `T`'s cells start with whether it is there: else `none` is a
/// value `T` never takes (an enum's `-1`).
fn tagged(inner: Ty) -> bool {
    !inner.has_niche()
}

/// An enum's case names, in order.
fn cases(i: u16, prelude: &HostPrelude) -> Vec<String> {
    prelude
        .enums
        .get(usize::from(i))
        .map(|e| e.cases.clone())
        .unwrap_or_default()
}

/// Whether `name`, a saved case's key, is case `case` of enum `enum_name`: its
/// own name's key or an old name's (`rain was drizzle`).
fn is_case(
    b: &mut FnBuilder,
    name: Local,
    prelude: &HostPrelude,
    enum_name: &str,
    case: &str,
) -> Local {
    let is = b.bin64(BinOp::Eq, l(name), i64c(carry::key(case) as i64));
    for old in carry::case_was(prelude, enum_name, case) {
        let was = b.bin64(BinOp::Eq, l(name), i64c(carry::key(&old) as i64));
        b.assign(
            is,
            patina_ir::Expr::Bin(BinOp::Or, ValTy::I32, l(is), l(was)),
        );
    }
    is
}

/// The case of enum `i` whose key is at `p`, as [`encode`] writes it: `to`'s first is
/// set when the enum has the case, and its second is the case.
pub fn read_case(
    b: &mut FnBuilder,
    i: u16,
    prelude: &HostPrelude,
    p: Local,
    (matched, case): (Local, Local),
) {
    let name = b.load(MemTy::I64, l(p), 0);
    let enum_name = (prelude.enums.get(usize::from(i))).map_or("", |e| e.name.as_str());
    for (ci, c) in cases(i, prelude).iter().enumerate() {
        let is = is_case(b, name, prelude, enum_name, c);
        b.if_(l(is), |b| {
            b.assign(case, patina_ir::Expr::Op(i32c(ci as i32)));
            b.assign(matched, patina_ir::Expr::Op(i32c(1)));
        });
    }
}

/// The cells the fields take.
fn width(fields: &[(String, Ty)]) -> u32 {
    fields
        .iter()
        .map(|(_, t)| patina_ir::lower::flat(*t).len() as u32)
        .sum()
}

/// The most bytes the value of keyed type `ty` in the cells of `f` from cell `*k`
/// of the slot at `offset` takes here, advancing `k`: records' heads, a struct's
/// length, a case's key, and each part as the cell codecs size it
/// ([`cells_size`]), a list's and a map's item by item.
pub fn size(
    b: &mut FnBuilder,
    ty: Ty,
    prelude: &HostPrelude,
    f: Local,
    offset: u32,
    k: &mut u32,
) -> Local {
    let at = |k: u32| offset + SLOT * k;
    match ty {
        Ty::Struct(s) => fields_size(b, &s.fields, prelude, f, offset, k),
        Ty::Enum(_) => {
            *k += 1;
            b.set(ValTy::I32, patina_ir::Expr::Op(i32c(12)))
        }
        Ty::Payload(pl) => {
            let tag = b.load(MemTy::I32, l(f), at(*k));
            *k += 1;
            let total = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(8)));
            for (ci, (_, fields)) in pl.cases.iter().enumerate() {
                let start = *k;
                let is = b.bin32(BinOp::Eq, l(tag), i32c(ci as i32));
                b.if_(l(is), |b| {
                    let one = fields_size(b, fields, prelude, f, offset, &mut start.clone());
                    add(b, total, l(one));
                });
                *k = start + width(fields);
            }
            total
        }
        Ty::Opt(inner) => {
            let there = there(b, *inner, f, at(*k));
            let total = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(1)));
            let start = *k + u32::from(tagged(*inner));
            b.if_(l(there), |b| {
                let one = size(b, *inner, prelude, f, offset, &mut start.clone());
                add(b, total, l(one));
            });
            *k += patina_ir::lower::flat(ty).len() as u32;
            total
        }
        Ty::List(_) | Ty::Map(_) => rows::size_cells(b, ty, prelude, (f, at(*k)), k),
        other => unreachable!("`{other}` is not kept by its parts' names"),
    }
}

/// A part's size: as [`size`] when it is kept by its parts' names, else as the
/// cell codecs write it.
fn part_size(
    b: &mut FnBuilder,
    ty: Ty,
    prelude: &HostPrelude,
    f: Local,
    offset: u32,
    k: &mut u32,
) -> Local {
    if keyed(ty) {
        size(b, ty, prelude, f, offset, k)
    } else {
        cells_size(b, ty, f, offset, k)
    }
}

/// A struct's (or a case's) fields' size: their length, and each as a record.
fn fields_size(
    b: &mut FnBuilder,
    fields: &[(String, Ty)],
    prelude: &HostPrelude,
    f: Local,
    offset: u32,
    k: &mut u32,
) -> Local {
    let size = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(4)));
    for (_, t) in fields {
        let one = part_size(b, *t, prelude, f, offset, k);
        let one = b.bin32(BinOp::Add, l(one), i32c(RECORD_HEAD + 8));
        add(b, size, l(one));
    }
    size
}

/// `to += by`.
fn add(b: &mut FnBuilder, to: Local, by: patina_ir::Operand) {
    b.assign(to, patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(to), by));
}

/// Whether the optional whose cells start at byte `at` of `f`, a `T?` of `inner`,
/// holds a value: its tag, or its `T` other than the value it never takes.
fn there(b: &mut FnBuilder, inner: Ty, f: Local, at: u32) -> Local {
    let first = b.load(MemTy::I32, l(f), at);
    if tagged(inner) {
        b.bin32(BinOp::Ne, l(first), i32c(0))
    } else {
        b.bin32(BinOp::Ne, l(first), i32c(-1))
    }
}

/// Writes the value of keyed type `ty` in the cells of `f` from cell `*k` of the
/// slot at `offset` at `p`, advancing both.
pub fn encode(
    b: &mut FnBuilder,
    ty: Ty,
    prelude: &HostPrelude,
    (p, f): (Local, Local),
    offset: u32,
    k: &mut u32,
) {
    let at = |k: u32| offset + SLOT * k;
    match ty {
        Ty::Struct(s) => encode_fields(b, &s.fields, prelude, (p, f), offset, k),
        Ty::Enum(i) => {
            let v = b.load(MemTy::I32, l(f), at(*k));
            *k += 1;
            let name = b.set(ValTy::I64, patina_ir::Expr::Op(i64c(0)));
            for (ci, case) in cases(i, prelude).iter().enumerate() {
                let is = b.bin32(BinOp::Eq, l(v), i32c(ci as i32));
                b.if_(l(is), |b| {
                    b.assign(name, patina_ir::Expr::Op(i64c(carry::key(case) as i64)))
                });
            }
            b.store(MemTy::I64, l(p), 0, l(name));
            b.store(MemTy::I32, l(p), 8, i32c(0));
            advance(b, p, i32c(12));
        }
        Ty::Payload(pl) => {
            let tag = b.load(MemTy::I32, l(f), at(*k));
            *k += 1;
            for (ci, (case, fields)) in pl.cases.iter().enumerate() {
                let start = *k;
                let is = b.bin32(BinOp::Eq, l(tag), i32c(ci as i32));
                b.if_(l(is), |b| {
                    b.store(MemTy::I64, l(p), 0, i64c(carry::key(case) as i64));
                    advance(b, p, i32c(8));
                    encode_fields(b, fields, prelude, (p, f), offset, &mut start.clone());
                });
                *k = start + width(fields);
            }
        }
        Ty::Opt(inner) => {
            let there = there(b, *inner, f, at(*k));
            b.store(MemTy::U8, l(p), 0, l(there));
            advance(b, p, i32c(1));
            let start = *k + u32::from(tagged(*inner));
            b.if_(l(there), |b| {
                encode(b, *inner, prelude, (p, f), offset, &mut start.clone())
            });
            *k += patina_ir::lower::flat(ty).len() as u32;
        }
        Ty::List(_) | Ty::Map(_) => rows::encode_cells(b, ty, prelude, (p, f), at(*k), k),
        other => unreachable!("`{other}` is not kept by its parts' names"),
    }
}

/// A part written at `p`: as [`encode`] when it is kept by its parts' names, else
/// as the cell codecs write it.
fn encode_part(
    b: &mut FnBuilder,
    ty: Ty,
    prelude: &HostPrelude,
    (p, f): (Local, Local),
    offset: u32,
    k: &mut u32,
) {
    if keyed(ty) {
        encode(b, ty, prelude, (p, f), offset, k);
    } else {
        encode_cells(b, ty, p, f, offset, k);
    }
}

/// A struct's (or a case's) fields as records, after their length.
fn encode_fields(
    b: &mut FnBuilder,
    fields: &[(String, Ty)],
    prelude: &HostPrelude,
    (p, f): (Local, Local),
    offset: u32,
    k: &mut u32,
) {
    let head = b.set(ValTy::I32, patina_ir::Expr::Op(l(p)));
    advance(b, p, i32c(4));
    for (name, t) in fields {
        b.store(MemTy::I64, l(p), 0, i64c(carry::key(name) as i64));
        let record = b.set(ValTy::I32, patina_ir::Expr::Op(l(p)));
        let saved = carry::key(&carry::saved_type(*t, prelude));
        b.store(MemTy::I64, l(p), RECORD_HEAD as u32, i64c(saved as i64));
        advance(b, p, i32c(RECORD_HEAD + 8));
        encode_part(b, *t, prelude, (p, f), offset, k);
        let from = b.bin32(BinOp::Add, l(record), i32c(RECORD_HEAD));
        let len = b.bin32(BinOp::Sub, l(p), l(from));
        b.store(MemTy::I32, l(record), 8, l(len));
    }
    let from = b.bin32(BinOp::Add, l(head), i32c(4));
    let len = b.bin32(BinOp::Sub, l(p), l(from));
    b.store(MemTy::I32, l(head), 0, l(len));
}

/// Reads a value of keyed type `ty` at `p` into the cells of `f` from cell `*k` of
/// the slot at `offset`, advancing both: a struct field by field, each from the
/// record of its name; an enum by its case's name; a list or a map item by item. A
/// field no record holds, a field saved as a type it doesn't take, and a case `ty`
/// doesn't have keep the cells' starting value, a struct's field or a case's value
/// with a default its default. Inside a list's or a map's item (`lost`, the item's
/// flag) cells have no starting value: such a part with no default sets the flag,
/// and the item drops out.
pub fn decode(
    b: &mut FnBuilder,
    ty: Ty,
    prelude: &HostPrelude,
    (p, f): (Local, Local),
    (offset, k): (u32, &mut u32),
    lost: Option<Local>,
) {
    let at = |k: u32| offset + SLOT * k;
    match ty {
        Ty::Struct(s) => {
            let defaults = prelude
                .struct_of(ty)
                .map(|sig| sig.defaults.clone())
                .unwrap_or_default();
            decode_fields(
                b,
                (&s.fields, &defaults),
                prelude,
                (p, f),
                (offset, k),
                lost,
            )
        }
        Ty::Enum(i) => {
            let matched = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
            let case = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
            read_case(b, i, prelude, p, (matched, case));
            let len = b.load(MemTy::I32, l(p), 8);
            advance(b, p, i32c(12));
            advance(b, p, l(len));
            b.if_(l(matched), |b| b.store(MemTy::I32, l(f), at(*k), l(case)));
            lose_unless(b, lost, matched);
            *k += 1;
        }
        Ty::Payload(pl) => {
            let name = b.load(MemTy::I64, l(p), 0);
            advance(b, p, i32c(8));
            // Past the case's fields whether or not `ty` has the case.
            let len = b.load(MemTy::I32, l(p), 0);
            let past = b.bin32(BinOp::Add, l(p), i32c(4));
            let past = b.bin32(BinOp::Add, l(past), l(len));
            let tag = *k;
            *k += 1;
            let matched = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
            for (ci, (case, fields)) in pl.cases.iter().enumerate() {
                let start = *k;
                let is = is_case(b, name, prelude, &pl.name, case);
                let defaults = prelude.case_defaults(ty, ci);
                b.if_(l(is), |b| {
                    b.store(MemTy::I32, l(f), at(tag), i32c(ci as i32));
                    b.assign(matched, patina_ir::Expr::Op(i32c(1)));
                    decode_fields(
                        b,
                        (fields, &defaults),
                        prelude,
                        (p, f),
                        (offset, &mut start.clone()),
                        lost,
                    );
                });
                *k = start + width(fields);
            }
            lose_unless(b, lost, matched);
            b.assign(p, patina_ir::Expr::Op(l(past)));
        }
        // Saved as `none`: `none`. Saved there: the value, into a `T` that is.
        Ty::Opt(inner) => {
            let there = b.load(MemTy::U8, l(p), 0);
            advance(b, p, i32c(1));
            let start = *k;
            *k += patina_ir::lower::flat(ty).len() as u32;
            b.if_else(
                l(there),
                |b| {
                    let mut at_inner = start;
                    if tagged(*inner) {
                        b.store(MemTy::I32, l(f), at(start), i32c(1));
                        at_inner += 1;
                    }
                    decode(b, *inner, prelude, (p, f), (offset, &mut at_inner), lost);
                },
                |b| {
                    let none = if tagged(*inner) { 0 } else { -1 };
                    b.store(MemTy::I32, l(f), at(start), i32c(none));
                },
            );
        }
        Ty::List(_) | Ty::Map(_) => rows::decode_cells(b, (ty, ty), prelude, (p, f), at(*k), k),
        other => unreachable!("`{other}` is not kept by its parts' names"),
    }
}

/// Set an item's flag `lost` when `kept` is 0: a part of it had nothing to carry.
fn lose_unless(b: &mut FnBuilder, lost: Option<Local>, kept: Local) {
    if let Some(lost) = lost {
        let gone = b.un(UnOp::Eqz, ValTy::I32, l(kept));
        b.assign(
            lost,
            patina_ir::Expr::Bin(BinOp::Or, ValTy::I32, l(lost), l(gone)),
        );
    }
}

/// A part read at `p`: as [`decode`] when it is kept by its parts' names, else as
/// the cell codecs read it.
fn decode_part(
    b: &mut FnBuilder,
    ty: Ty,
    prelude: &HostPrelude,
    (p, f): (Local, Local),
    (offset, k): (u32, &mut u32),
    lost: Option<Local>,
) {
    if keyed(ty) {
        decode(b, ty, prelude, (p, f), (offset, k), lost);
    } else {
        decode_cells(b, ty, p, f, offset, k);
    }
}

/// A part saved as `from` read at `p` into one of type `to`, which it is or is widened
/// to ([`Carry::Inside`]): an `int` into a `float`, a `T` into a `T?`, and what a list,
/// a map or an optional holds the same way.
fn decode_from(
    b: &mut FnBuilder,
    (from, to): (Ty, Ty),
    prelude: &HostPrelude,
    (p, f): (Local, Local),
    (offset, k): (u32, &mut u32),
    lost: Option<Local>,
) {
    let at = |k: u32| offset + SLOT * k;
    match (from, to) {
        (from, to) if from == to => decode_part(b, to, prelude, (p, f), (offset, k), lost),
        (Ty::Int, Ty::Float) => {
            let u = read_varint(b, p);
            let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
            let low = b.bin64(BinOp::And, l(u), i64c(1));
            let neg = b.bin64(BinOp::Sub, i64c(0), l(low));
            let v = b.bin64(BinOp::Xor, l(half), l(neg));
            let x = b.un(UnOp::I64ToF64, ValTy::I64, l(v));
            b.store(MemTy::F64, l(f), at(*k), l(x));
            *k += 1;
        }
        (from, Ty::Opt(inner)) => {
            let start = *k;
            *k += patina_ir::lower::flat(to).len() as u32;
            let tag = tagged(*inner);
            // The inner's cells hold nothing until it is read: zero, as `none`'s are.
            for (j, v) in patina_ir::lower::none_of(to).into_iter().enumerate() {
                let t = patina_ir::lower::flat(to)[j];
                b.store(crate::codec::cell_mem(t), l(f), at(start + j as u32), v);
            }
            let saved = match from {
                Ty::Opt(t) => *t,
                t => t,
            };
            let there = |b: &mut FnBuilder| {
                let mut at_inner = start;
                if tag {
                    b.store(MemTy::I32, l(f), at(start), i32c(1));
                    at_inner += 1;
                }
                decode_from(
                    b,
                    (saved, *inner),
                    prelude,
                    (p, f),
                    (offset, &mut at_inner),
                    lost,
                );
                // An entity that is gone reads as `none`.
                if tag && (inner.is_carrier() || matches!(*inner, Ty::Thing(_))) {
                    let handle = b.load(MemTy::I64, l(f), at(start + 1));
                    let gone = patina_ir::lower::task_rt::GONE;
                    let gone = b.bin64(BinOp::Eq, l(handle), i64c(gone));
                    b.if_(l(gone), |b| b.store(MemTy::I32, l(f), at(start), i32c(0)));
                }
            };
            if matches!(from, Ty::Opt(_)) {
                let some = b.load(MemTy::U8, l(p), 0);
                advance(b, p, i32c(1));
                b.if_(l(some), there);
            } else {
                there(b);
            }
        }
        (Ty::List(_), Ty::List(_)) | (Ty::Map(_), Ty::Map(_)) => {
            rows::decode_cells(b, (from, to), prelude, (p, f), at(*k), k)
        }
        (from, to) => unreachable!("a `{from}` is never widened to a `{to}`"),
    }
}

/// A struct's (or a case's) fields from their records, each into its cells; a field
/// with nothing to carry and a default (`defaults`, by field) starts at it, and one
/// with none, inside an item, loses the item (`lost`).
fn decode_fields(
    b: &mut FnBuilder,
    (fields, defaults): (&[(String, Ty)], &[Option<Const>]),
    prelude: &HostPrelude,
    (p, f): (Local, Local),
    (offset, k): (u32, &mut u32),
    lost: Option<Local>,
) {
    let len = b.load(MemTy::I32, l(p), 0);
    let start = b.bin32(BinOp::Add, l(p), i32c(4));
    let end = b.bin32(BinOp::Add, l(start), l(len));
    for (i, (name, t)) in fields.iter().enumerate() {
        let cell = *k;
        *k += patina_ir::lower::flat(*t).len() as u32;
        let key = i64c(carry::key(name) as i64);
        let r = b.call_fn(FIND, vec![l(start), l(end), key], &[ValTy::I32; 2]);
        let typed = b.bin32(BinOp::GeU, l(r[1]), i32c(8));
        let found = b.bin32(BinOp::Ne, l(r[0]), i32c(0));
        let found = b.bin32(BinOp::And, l(found), l(typed));
        let carried = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
        b.if_(l(found), |b| {
            let saved = b.load(MemTy::I64, l(r[0]), 0);
            let q = b.bin32(BinOp::Add, l(r[0]), i32c(8));
            let rest = b.bin32(BinOp::Sub, l(r[1]), i32c(8));
            for (text, how) in carry::sources(*t, prelude) {
                let is = b.bin64(BinOp::Eq, l(saved), i64c(carry::key(&text) as i64));
                b.if_(l(is), |b| {
                    b.assign(carried, patina_ir::Expr::Op(i32c(1)));
                    carry_cells(b, (*t, how), prelude, [q, rest], f, (offset, cell), lost)
                });
            }
        });
        // A new field starts at its starting value: its default [decisions: Saved
        // state across versions; the audit's fixes, 2026-12-08]. In an item, one
        // with no default has none, and the item drops out.
        if let Some(Some(c)) = defaults.get(i) {
            let fresh = b.un(UnOp::Eqz, ValTy::I32, l(carried));
            b.if_(l(fresh), |b| {
                default_cells(b, *t, c, f, offset + SLOT * cell)
            });
        } else {
            lose_unless(b, lost, carried);
        }
    }
    b.assign(p, patina_ir::Expr::Op(l(end)));
}

/// A field's default `c`, of type `ty`, into the cells of `f` from byte `at`, as
/// [`crate::start::cells`] lays a starting value out; text and a list's rows are
/// built in the call's heap. A default with no cells (a compiler bug the build
/// reports elsewhere) writes nothing.
fn default_cells(b: &mut FnBuilder, ty: Ty, c: &Const, f: Local, at: u32) {
    let Ok(cells) = crate::start::cells(ty, c, None) else {
        return;
    };
    write_cells(b, &cells, f, at);
}

/// `cells` into memory at `f` from byte `at`, one every eight bytes; a text's and a
/// list's take two, where they are and how many.
fn write_cells(b: &mut FnBuilder, cells: &[crate::start::Cell], f: Local, mut at: u32) {
    use crate::start::Cell;
    for cell in cells {
        match cell {
            Cell::I32(n) => b.store(MemTy::I32, l(f), at, i32c(*n)),
            Cell::I64(n) => b.store(MemTy::I64, l(f), at, i64c(*n)),
            Cell::F64(bits) => b.store(MemTy::F64, l(f), at, patina_ir::Operand::F64(*bits)),
            Cell::Text(bytes) => {
                let n = bytes.len() as i32;
                let buf = b.call_fn(runtime::ALLOC, vec![i32c(n), i32c(1)], &[ValTy::I32])[0];
                for (off, byte) in bytes.iter().enumerate() {
                    b.store(MemTy::U8, l(buf), off as u32, i32c(i32::from(*byte)));
                }
                b.store(MemTy::I32, l(f), at, l(buf));
                at += SLOT;
                b.store(MemTy::I32, l(f), at, i32c(n));
            }
            Cell::List { stride, items } => {
                let size = (*stride as usize * items.len()).max(8) as i32;
                let rows = b.call_fn(runtime::ALLOC, vec![i32c(size), i32c(8)], &[ValTy::I32])[0];
                for (j, item) in items.iter().enumerate() {
                    write_cells(b, item, rows, j as u32 * stride);
                }
                b.store(MemTy::I32, l(f), at, l(rows));
                at += SLOT;
                b.store(MemTy::I32, l(f), at, i32c(items.len() as i32));
            }
        }
        at += SLOT;
    }
}

/// A saved value at `q` (`rest` bytes) into the cells of `f` from cell `k` of the
/// slot at `offset`, of type `ty`, carried as `how` says; `lost` is the flag of the
/// item it is in, if any ([`decode`]).
pub fn carry_cells(
    b: &mut FnBuilder,
    (ty, how): (Ty, Carry),
    prelude: &HostPrelude,
    [q, rest]: [Local; 2],
    f: Local,
    (offset, k): (u32, u32),
    lost: Option<Local>,
) {
    let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(q)));
    match (how, ty) {
        (Carry::Same, t) => decode_part(b, t, prelude, (p, f), (offset, &mut k.clone()), lost),
        (Carry::IntToFloat, t) => {
            let widened = (Ty::Int, t);
            decode_from(b, widened, prelude, (p, f), (offset, &mut k.clone()), lost)
        }
        (Carry::Inside(from), t) => {
            let widened = (from, t);
            decode_from(b, widened, prelude, (p, f), (offset, &mut k.clone()), lost)
        }
        // A struct or an enum made optional: there, then the value as it was kept.
        (Carry::Optional, Ty::Opt(inner)) if keyed(*inner) => {
            let mut at = k;
            if !inner.has_niche() {
                b.store(MemTy::I32, l(f), offset + SLOT * k, i32c(1));
                at += 1;
            }
            decode(b, *inner, prelude, (p, f), (offset, &mut at), lost);
        }
        // Any other `T?`: a byte that says it holds one, then the `T`.
        (Carry::Optional, t) => {
            let buf = optional_bytes(b, q, rest);
            b.assign(p, patina_ir::Expr::Op(l(buf)));
            decode_cells(b, t, p, f, offset, &mut k.clone());
        }
    }
}

/// The `rest` bytes at `q` after a byte of 1: a `T`'s bytes as a `T?` that holds
/// it, in the call's heap.
pub fn optional_bytes(b: &mut FnBuilder, q: Local, rest: Local) -> Local {
    let n = b.bin32(BinOp::Add, l(rest), i32c(1));
    let buf = b.call_fn(runtime::ALLOC, vec![l(n), i32c(8)], &[ValTy::I32])[0];
    b.store(MemTy::U8, l(buf), 0, i32c(1));
    let body = b.bin32(BinOp::Add, l(buf), i32c(1));
    b.emit(Inst::Copy {
        dst: l(body),
        src: l(q),
        len: l(rest),
    });
    buf
}
