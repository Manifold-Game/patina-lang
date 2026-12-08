//! Structs and enums in saved state, by their parts' names: what lets another build
//! read a struct field by field and an enum by its case names ([`crate::carry`]).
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
//!
//! A field's value is written as the cell codecs write it ([`crate::codec`]), or as
//! here when it is a struct or an enum itself. A struct or an enum a list, a map or
//! an optional holds is written whole, in the cell format, and compared whole.
//!
//! A value is read into the cells of a frame from cell `k` of the slot at `offset`,
//! as the cell codecs read one: a var's struct or enum is laid out so.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::SLOT;
use patina_ir::{BinOp, Inst, Local, MemTy, UnOp, ValTy, runtime};
use patina_sema::{HostPrelude, Ty};

use super::{FIND, RECORD_HEAD};
use crate::carry::{self, Carry};
use crate::codec::{advance, decode_cells, encode_cells, read_varint};

/// Whether a value of `ty` is kept by its parts' names: a struct, an enum, an
/// enum whose cases carry values, and an optional one.
pub fn keyed(ty: Ty) -> bool {
    match ty {
        Ty::Struct(_) | Ty::Enum(_) | Ty::Payload(_) => true,
        Ty::Opt(t) => keyed(*t),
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

/// The cells the fields take.
fn width(fields: &[(String, Ty)]) -> u32 {
    fields
        .iter()
        .map(|(_, t)| patina_ir::lower::flat(*t).len() as u32)
        .sum()
}

/// The most bytes a value of `ty` takes here beyond what the cell codecs would
/// write for it ([`crate::codec::cells_size`]): records' heads, a struct's length,
/// a case's key.
pub fn overhead(ty: Ty) -> i32 {
    let fields = |fs: &[(String, Ty)]| -> i32 {
        4 + fs
            .iter()
            .map(|(_, t)| RECORD_HEAD + 8 + overhead(*t))
            .sum::<i32>()
    };
    match ty {
        Ty::Struct(s) => fields(&s.fields),
        Ty::Enum(_) => 12,
        Ty::Payload(p) => 8 + p.cases.iter().map(|(_, fs)| fields(fs)).max().unwrap_or(4),
        Ty::Opt(t) => 1 + overhead(*t),
        _ => 0,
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
            let first = b.load(MemTy::I32, l(f), at(*k));
            let there = if tagged(*inner) {
                b.bin32(BinOp::Ne, l(first), i32c(0))
            } else {
                b.bin32(BinOp::Ne, l(first), i32c(-1))
            };
            b.store(MemTy::U8, l(p), 0, l(there));
            advance(b, p, i32c(1));
            let start = *k + u32::from(tagged(*inner));
            b.if_(l(there), |b| {
                encode(b, *inner, prelude, (p, f), offset, &mut start.clone())
            });
            *k += patina_ir::lower::flat(ty).len() as u32;
        }
        other => unreachable!("`{other}` is not kept by its parts' names"),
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
        if keyed(*t) {
            encode(b, *t, prelude, (p, f), offset, k);
        } else {
            encode_cells(b, *t, p, f, offset, k);
        }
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
/// record of its name; an enum by its case's name. A field no record holds, a field
/// saved as a type it doesn't take, and a case `ty` doesn't have keep the cells'
/// starting value.
pub fn decode(
    b: &mut FnBuilder,
    ty: Ty,
    prelude: &HostPrelude,
    (p, f): (Local, Local),
    offset: u32,
    k: &mut u32,
) {
    let at = |k: u32| offset + SLOT * k;
    match ty {
        Ty::Struct(s) => decode_fields(b, &s.fields, prelude, (p, f), offset, k),
        Ty::Enum(i) => {
            let name = b.load(MemTy::I64, l(p), 0);
            let len = b.load(MemTy::I32, l(p), 8);
            advance(b, p, i32c(12));
            advance(b, p, l(len));
            for (ci, case) in cases(i, prelude).iter().enumerate() {
                let is = b.bin64(BinOp::Eq, l(name), i64c(carry::key(case) as i64));
                b.if_(l(is), |b| {
                    b.store(MemTy::I32, l(f), at(*k), i32c(ci as i32))
                });
            }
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
            for (ci, (case, fields)) in pl.cases.iter().enumerate() {
                let start = *k;
                let is = b.bin64(BinOp::Eq, l(name), i64c(carry::key(case) as i64));
                b.if_(l(is), |b| {
                    b.store(MemTy::I32, l(f), at(tag), i32c(ci as i32));
                    decode_fields(b, fields, prelude, (p, f), offset, &mut start.clone());
                });
                *k = start + width(fields);
            }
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
                    decode(b, *inner, prelude, (p, f), offset, &mut at_inner);
                },
                |b| {
                    let none = if tagged(*inner) { 0 } else { -1 };
                    b.store(MemTy::I32, l(f), at(start), i32c(none));
                },
            );
        }
        other => unreachable!("`{other}` is not kept by its parts' names"),
    }
}

/// A struct's (or a case's) fields from their records, each into its cells.
fn decode_fields(
    b: &mut FnBuilder,
    fields: &[(String, Ty)],
    prelude: &HostPrelude,
    (p, f): (Local, Local),
    offset: u32,
    k: &mut u32,
) {
    let len = b.load(MemTy::I32, l(p), 0);
    let start = b.bin32(BinOp::Add, l(p), i32c(4));
    let end = b.bin32(BinOp::Add, l(start), l(len));
    for (name, t) in fields {
        let cell = *k;
        *k += patina_ir::lower::flat(*t).len() as u32;
        let key = i64c(carry::key(name) as i64);
        let r = b.call_fn(FIND, vec![l(start), l(end), key], &[ValTy::I32; 2]);
        let typed = b.bin32(BinOp::GeU, l(r[1]), i32c(8));
        let found = b.bin32(BinOp::Ne, l(r[0]), i32c(0));
        let found = b.bin32(BinOp::And, l(found), l(typed));
        b.if_(l(found), |b| {
            let saved = b.load(MemTy::I64, l(r[0]), 0);
            let q = b.bin32(BinOp::Add, l(r[0]), i32c(8));
            let rest = b.bin32(BinOp::Sub, l(r[1]), i32c(8));
            for (text, how) in carry::sources(*t, prelude) {
                let is = b.bin64(BinOp::Eq, l(saved), i64c(carry::key(&text) as i64));
                b.if_(l(is), |b| {
                    carry_cells(b, *t, how, prelude, [q, rest], f, (offset, cell))
                });
            }
        });
    }
    b.assign(p, patina_ir::Expr::Op(l(end)));
}

/// A saved value at `q` (`rest` bytes) into the cells of `f` from cell `k` of the
/// slot at `offset`, of type `ty`, carried as `how` says.
pub fn carry_cells(
    b: &mut FnBuilder,
    ty: Ty,
    how: Carry,
    prelude: &HostPrelude,
    [q, rest]: [Local; 2],
    f: Local,
    (offset, k): (u32, u32),
) {
    let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(q)));
    match (how, ty) {
        (Carry::Same, t) if keyed(t) => decode(b, t, prelude, (p, f), offset, &mut k.clone()),
        (Carry::Same, t) => decode_cells(b, t, p, f, offset, &mut k.clone()),
        (Carry::IntToFloat, _) => {
            let u = read_varint(b, p);
            let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
            let low = b.bin64(BinOp::And, l(u), i64c(1));
            let neg = b.bin64(BinOp::Sub, i64c(0), l(low));
            let v = b.bin64(BinOp::Xor, l(half), l(neg));
            let x = b.un(UnOp::I64ToF64, ValTy::I64, l(v));
            b.store(MemTy::F64, l(f), offset + SLOT * k, l(x));
        }
        // A struct or an enum made optional: there, then the value as it was kept.
        (Carry::Optional, Ty::Opt(inner)) if keyed(*inner) => {
            let mut at = k;
            if !inner.has_niche() {
                b.store(MemTy::I32, l(f), offset + SLOT * k, i32c(1));
                at += 1;
            }
            decode(b, *inner, prelude, (p, f), offset, &mut at);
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
