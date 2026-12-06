//! Values across a call between mods: the arguments and the result of a function a
//! trait promises [X3, X4].
//!
//! The host carries them as bytes it never reads; caller and callee agree on what
//! they are by the trait's shape ([`crate::offers::shape`]). The bytes are postcard,
//! so a mod written against the engine's SDK reads and writes them with its own
//! types: a whole number is a zigzag varint, a float or a quantity eight bytes, a
//! bool one byte, an enum's case a varint (followed, for a case with values, by
//! that case's values and no other's), a string its length and bytes (a `text` too:
//! its message's bytes, a `pub fn`'s argument or result; rung 18, V), a struct its
//! fields in order, a place three floats, a block's place three whole numbers (an
//! `Area` is an enum of them), and an entity its handle and its lasting
//! id as two varints. A unique value, an amount or an item stack, is the handle the
//! run holds it by, which the callee holds from then on; a stack then its kind's key
//! and its count. A list is postcard's sequence (its length, then each item) and
//! a map a sequence of its entries in order, each its key then its value; each side
//! builds its own rows from them [crossmod-1], a list of entities at an entity row's
//! width [lists-seams S1]. In a call to a `pub fn` a thing is the engine's reference to
//! it ([`encode_thing`]), and a struct's trait value its struct's name and its bytes,
//! each a length and bytes [lists-seams S2, S3].
//!
//! Only what a `pub` trait's functions may take and give is here
//! (`HostPrelude::crosses`), and what a component's event may carry besides
//! (`HostPrelude::carries`: an asset, as its key's text, and a player); the
//! checker refuses the rest where it is written.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::SLOT;
use patina_ir::lower::flat;
use patina_ir::{BinOp, Expr, Inst, Local, MemTy, UnOp, ValTy, runtime};
use patina_sema::{Repr, Ty};

use crate::codec::{VARINT_WRITE, read_varint, read_varint32};

fn advance(b: &mut FnBuilder, p: Local, by: i32) {
    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(by)));
}

fn put_varint(b: &mut FnBuilder, p: Local, v: patina_ir::Operand) {
    let next = b.call_fn(VARINT_WRITE, vec![l(p), v], &[ValTy::I32])[0];
    b.assign(p, Expr::Op(l(next)));
}

/// The most bytes the fixed part of a value of `ty` takes: everything but the
/// bytes of its text, whose lengths are the locals pushed to `texts` (from `vals`,
/// the value's flat locals starting at `*k`).
pub fn room(ty: Ty, vals: &[Local], k: &mut usize, texts: &mut Vec<Local>) -> i32 {
    match ty {
        Ty::Int => {
            *k += 1;
            10
        }
        Ty::Float
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate => {
            *k += 1;
            8
        }
        Ty::Bool => {
            *k += 1;
            1
        }
        Ty::Enum(_) => {
            *k += 1;
            5
        }
        // Text, and an asset by its key [H2].
        Ty::Str | Ty::Text => {
            texts.push(vals[*k + 1]);
            *k += 2;
            10
        }
        Ty::Host(h) if h.repr == Repr::Asset => {
            texts.push(vals[*k + 1]);
            *k += 2;
            10
        }
        t if t.is_carrier() => {
            *k += 2;
            20
        }
        // A player: their peer, lasting id (high, low), and body (handle, lasting
        // id), five varints. Only a component's event carries one [H2].
        t if t.is_narrowed() => {
            *k += 5;
            50
        }
        // A thing: its case, handle and offer, then the entity's lasting id or the
        // cell's world and place, eight varints at most [lists-seams S2].
        Ty::Thing(_) => {
            *k += flat(ty).len();
            80
        }
        // A trait value held as bytes: its struct's name, then its bytes, each a
        // length and bytes. [`sized`] gives a decoded one's [lists-seams S3].
        Ty::Trait(_) => {
            texts.push(vals[*k + 1]);
            texts.push(vals[*k + 3]);
            *k += 4;
            10
        }
        Ty::Struct(s) => s.fields.iter().map(|(_, t)| room(*t, vals, k, texts)).sum(),
        Ty::Payload(p) => {
            *k += 1;
            5 + p
                .cases
                .iter()
                .map(|(_, fields)| {
                    fields
                        .iter()
                        .map(|(_, t)| room(*t, vals, k, texts))
                        .sum::<i32>()
                })
                .sum::<i32>()
        }
        Ty::Host(h) if h.repr.is_layout("point") => {
            *k += 3;
            24
        }
        // A block's place: three whole numbers [areas].
        Ty::Host(h) if h.repr.is_layout("blockpos") => {
            *k += 3;
            30
        }
        // A placed thing or a team, by its lasting id; `none` of one is 0 [K2g]. An
        // item's id (the one handle that crosses) by its value [O6].
        Ty::Host(h) if matches!(h.repr, Repr::Placed | Repr::Handle) => {
            *k += 1;
            10
        }
        // A `T?`: one whose `T` has a value it never takes is a `T`; any other says
        // whether it is there, then its value [K2g].
        Ty::Opt(t) if t.has_niche() => room(*t, vals, k, texts),
        Ty::Opt(t) => {
            *k += 1;
            1 + room(*t, vals, k, texts)
        }
        // A unique value: the handle the run holds it by [X4; rung 13].
        Ty::Conserved(_) => {
            *k += 1;
            5
        }
        // An item stack: its handle, then its kind's key and its count.
        Ty::Host(h) if h.repr.is_layout("stack") => {
            *k += 1;
            5 + room(Ty::Str, vals, k, texts) + room(Ty::Int, vals, k, texts)
        }
        other => {
            *k += flat(other).len();
            0
        }
    }
}

/// Write a value of `ty` at `p` (advancing it): its flat locals are `vals`
/// starting at `*k`.
pub fn encode(b: &mut FnBuilder, ty: Ty, vals: &[Local], k: &mut usize, p: Local) {
    match ty {
        Ty::Int => {
            let v = vals[*k];
            let dbl = b.bin64(BinOp::Shl, l(v), i64c(1));
            let sign = b.bin64(BinOp::ShrS, l(v), i64c(63));
            let zz = b.bin64(BinOp::Xor, l(dbl), l(sign));
            put_varint(b, p, l(zz));
            *k += 1;
        }
        Ty::Float
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate => {
            b.store(MemTy::F64, l(p), 0, l(vals[*k]));
            advance(b, p, 8);
            *k += 1;
        }
        Ty::Bool => {
            let nz = b.bin32(BinOp::Ne, l(vals[*k]), i32c(0));
            b.store(MemTy::U8, l(p), 0, l(nz));
            advance(b, p, 1);
            *k += 1;
        }
        Ty::Enum(_) => {
            let case = b.un(UnOp::ExtendU, ValTy::I32, l(vals[*k]));
            put_varint(b, p, l(case));
            *k += 1;
        }
        Ty::Str | Ty::Text => {
            let (at, n) = (vals[*k], vals[*k + 1]);
            let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
            put_varint(b, p, l(n64));
            b.emit(Inst::Copy {
                dst: l(p),
                src: l(at),
                len: l(n),
            });
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
            *k += 2;
        }
        Ty::Host(h) if h.repr == Repr::Asset => encode(b, Ty::Str, vals, k, p),
        t if t.is_carrier() => {
            put_varint(b, p, l(vals[*k]));
            put_varint(b, p, l(vals[*k + 1]));
            *k += 2;
        }
        t if t.is_narrowed() => {
            for i in 0..5 {
                put_varint(b, p, l(vals[*k + i]));
            }
            *k += 5;
        }
        Ty::Thing(_) => {
            encode_thing(b, &vals[*k..], p);
            *k += flat(ty).len();
        }
        Ty::Trait(t) => {
            let (name, nlen) = (vals[*k], vals[*k + 1]);
            let (bytes, n) = trait_bytes(b, t, vals[*k + 2], vals[*k + 3]);
            for (at, len) in [(name, nlen), (bytes, n)] {
                let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(len));
                put_varint(b, p, l(n64));
                b.emit(Inst::Copy {
                    dst: l(p),
                    src: l(at),
                    len: l(len),
                });
                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(len)));
            }
            *k += 4;
        }
        Ty::Struct(s) => {
            for (_, t) in &s.fields {
                encode(b, *t, vals, k, p);
            }
        }
        Ty::Payload(pl) => {
            let case = vals[*k];
            *k += 1;
            let case64 = b.un(UnOp::ExtendU, ValTy::I32, l(case));
            put_varint(b, p, l(case64));
            // Only the case it is carries its values.
            for (ci, (_, fields)) in pl.cases.iter().enumerate() {
                let start = *k;
                let width: usize = fields.iter().map(|(_, t)| flat(*t).len()).sum();
                if width > 0 {
                    let is = b.bin32(BinOp::Eq, l(case), i32c(ci as i32));
                    b.if_(l(is), |b| {
                        let mut inner = start;
                        for (_, t) in fields {
                            encode(b, *t, vals, &mut inner, p);
                        }
                    });
                }
                *k = start + width;
            }
        }
        Ty::Host(h) if h.repr.is_layout("point") => {
            for i in 0..3 {
                b.store(MemTy::F64, l(p), 8 * i, l(vals[*k + i as usize]));
            }
            advance(b, p, 24);
            *k += 3;
        }
        Ty::Host(h) if h.repr.is_layout("blockpos") => {
            for _ in 0..3 {
                encode(b, Ty::Int, vals, k, p);
            }
        }
        // A unique value: the handle the run holds it by, a varint, which the
        // callee holds from then on [X4; rung 13].
        Ty::Conserved(_) => {
            let wide = b.un(UnOp::ExtendU, ValTy::I32, l(vals[*k]));
            put_varint(b, p, l(wide));
            *k += 1;
        }
        // An item stack, unique too: the handle the run holds it by, which the callee
        // holds from then on, then what it shows, its kind's key and its count (the
        // engine keeps amounts and stacks in one table of held values) [X4; ladder-on-
        // base C1].
        Ty::Host(h) if h.repr.is_layout("stack") => {
            let wide = b.un(UnOp::ExtendU, ValTy::I32, l(vals[*k]));
            put_varint(b, p, l(wide));
            *k += 1;
            encode(b, Ty::Str, vals, k, p);
            encode(b, Ty::Int, vals, k, p);
        }
        // A placed thing or a team: its lasting id, a varint [K2g]; an item's id, its
        // value [O6].
        Ty::Host(h) if matches!(h.repr, Repr::Placed | Repr::Handle) => {
            put_varint(b, p, l(vals[*k]));
            *k += 1;
        }
        // A list: its length, then each item; a map: its length, then each entry's
        // key and value, in the order they were put in [crossmod-1].
        Ty::List(item) => {
            let (rows, n) = (vals[*k], vals[*k + 1]);
            *k += 2;
            let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
            put_varint(b, p, l(n64));
            each_row(b, &[*item], rows, n, |b, parts| {
                encode(b, *item, &parts[0], &mut 0, p);
            });
        }
        Ty::Map(kv) => {
            let (key, value) = (kv.0, kv.1);
            let (rows, n) = (vals[*k], vals[*k + 1]);
            *k += 2;
            let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
            put_varint(b, p, l(n64));
            each_row(b, &[key, value], rows, n, |b, parts| {
                encode(b, key, &parts[0], &mut 0, p);
                encode(b, value, &parts[1], &mut 0, p);
            });
        }
        Ty::Opt(t) if t.has_niche() => encode(b, *t, vals, k, p),
        // A byte saying whether it is there, then its value when it is [K2g].
        Ty::Opt(t) => {
            let tag = vals[*k];
            b.store(MemTy::U8, l(p), 0, l(tag));
            advance(b, p, 1);
            *k += 1;
            let start = *k;
            b.if_(l(tag), |b| {
                let mut inner = start;
                encode(b, *t, vals, &mut inner, p);
            });
            *k = start + flat(*t).len();
        }
        // Nothing else crosses (the checker's rule); nothing is written for it.
        other => *k += flat(other).len(),
    }
}

/// Read a value of `ty` at `p` (advancing it) into its flat locals: `outs` starting
/// at `*k`. Text is read in place: its bytes are the caller's, which outlive the
/// call.
pub fn decode(b: &mut FnBuilder, ty: Ty, outs: &[Local], k: &mut usize, p: Local) {
    match ty {
        Ty::Int => {
            let u = read_varint(b, p);
            let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
            let low = b.bin64(BinOp::And, l(u), i64c(1));
            let mask = b.bin64(BinOp::Sub, i64c(0), l(low));
            b.assign(
                outs[*k],
                Expr::Bin(BinOp::Xor, ValTy::I64, l(half), l(mask)),
            );
            *k += 1;
        }
        Ty::Float
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate => {
            let v = b.load(MemTy::F64, l(p), 0);
            b.assign(outs[*k], Expr::Op(l(v)));
            advance(b, p, 8);
            *k += 1;
        }
        Ty::Bool => {
            let v = b.load(MemTy::U8, l(p), 0);
            b.assign(outs[*k], Expr::Bin(BinOp::Ne, ValTy::I32, l(v), i32c(0)));
            advance(b, p, 1);
            *k += 1;
        }
        Ty::Enum(_) => {
            let v = read_varint(b, p);
            b.assign(outs[*k], Expr::Un(UnOp::Wrap, ValTy::I64, l(v)));
            *k += 1;
        }
        Ty::Str | Ty::Text => {
            let n = read_varint(b, p);
            b.assign(outs[*k], Expr::Op(l(p)));
            b.assign(outs[*k + 1], Expr::Un(UnOp::Wrap, ValTy::I64, l(n)));
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(outs[*k + 1])));
            *k += 2;
        }
        Ty::Host(h) if h.repr == Repr::Asset => decode(b, Ty::Str, outs, k, p),
        t if t.is_carrier() => {
            let handle = read_varint(b, p);
            b.assign(outs[*k], Expr::Op(l(handle)));
            let id = read_varint(b, p);
            b.assign(outs[*k + 1], Expr::Op(l(id)));
            *k += 2;
        }
        t if t.is_narrowed() => {
            for i in 0..5 {
                let v = read_varint(b, p);
                b.assign(outs[*k + i], Expr::Op(l(v)));
            }
            *k += 5;
        }
        Ty::Thing(_) => {
            decode_thing(b, &outs[*k..], p);
            *k += flat(ty).len();
        }
        // A trait value as bytes, its name and bytes where the answer holds them:
        // a call through it finds its struct by the name, as a data value's does
        // [lists-seams S3].
        Ty::Trait(_) => {
            for j in [0, 2] {
                let n = read_varint(b, p);
                b.assign(outs[*k + j], Expr::Op(l(p)));
                b.assign(outs[*k + j + 1], Expr::Un(UnOp::Wrap, ValTy::I64, l(n)));
                b.assign(
                    p,
                    Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(outs[*k + j + 1])),
                );
            }
            *k += 4;
        }
        Ty::Struct(s) => {
            for (_, t) in &s.fields {
                decode(b, *t, outs, k, p);
            }
        }
        Ty::Payload(pl) => {
            let v = read_varint(b, p);
            let case = outs[*k];
            b.assign(case, Expr::Un(UnOp::Wrap, ValTy::I64, l(v)));
            *k += 1;
            for (ci, (_, fields)) in pl.cases.iter().enumerate() {
                let start = *k;
                let width: usize = fields.iter().map(|(_, t)| flat(*t).len()).sum();
                if width > 0 {
                    let is = b.bin32(BinOp::Eq, l(case), i32c(ci as i32));
                    b.if_(l(is), |b| {
                        let mut inner = start;
                        for (_, t) in fields {
                            decode(b, *t, outs, &mut inner, p);
                        }
                    });
                }
                *k = start + width;
            }
        }
        Ty::Host(h) if h.repr.is_layout("point") => {
            for i in 0..3 {
                let v = b.load(MemTy::F64, l(p), 8 * i);
                b.assign(outs[*k + i as usize], Expr::Op(l(v)));
            }
            advance(b, p, 24);
            *k += 3;
        }
        Ty::Host(h) if h.repr.is_layout("blockpos") => {
            for _ in 0..3 {
                decode(b, Ty::Int, outs, k, p);
            }
        }
        Ty::Conserved(_) => {
            let v = read_varint(b, p);
            b.assign(outs[*k], Expr::Un(UnOp::Wrap, ValTy::I64, l(v)));
            *k += 1;
        }
        Ty::Host(h) if h.repr.is_layout("stack") => {
            let v = read_varint(b, p);
            b.assign(outs[*k], Expr::Un(UnOp::Wrap, ValTy::I64, l(v)));
            *k += 1;
            decode(b, Ty::Str, outs, k, p);
            decode(b, Ty::Int, outs, k, p);
        }
        Ty::Host(h) if matches!(h.repr, Repr::Placed | Repr::Handle) => {
            let v = read_varint(b, p);
            b.assign(outs[*k], Expr::Op(l(v)));
            *k += 1;
        }
        // A list and a map into rows of this side's own [crossmod-1].
        Ty::List(item) => {
            let n = read_varint32(b, p);
            let stride = row_width(&[*item]) as i32;
            let bytes = b.bin32(BinOp::Mul, l(n), i32c(stride));
            let rows = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
            fill_rows(b, &[*item], rows, n, p);
            b.assign(outs[*k], Expr::Op(l(rows)));
            b.assign(outs[*k + 1], Expr::Op(l(n)));
            *k += 2;
        }
        Ty::Map(kv) => {
            use patina_ir::maps::{CAP_AT, HEADER, INDEX_AT, LOW_AT, READ_AT, TABLE_AT};
            let parts = [kv.0, kv.1];
            let n = read_varint32(b, p);
            let rows = b.set(ValTy::I32, Expr::Op(i32c(0)));
            let some = b.bin32(BinOp::Ne, l(n), i32c(0));
            b.if_(l(some), |b| {
                // Rows after their header, as a map nested in a value keeps them
                // (`codec::decode_nested_map`): room for as many as there are, none
                // read, none changed, no index yet.
                let stride = row_width(&parts) as i32;
                let bytes = b.bin32(BinOp::Mul, l(n), i32c(stride));
                let size = b.bin32(BinOp::Add, l(bytes), i32c(HEADER));
                let base = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
                b.store(MemTy::I32, l(base), CAP_AT, l(n));
                b.store(MemTy::I32, l(base), READ_AT, i32c(0));
                b.store(MemTy::I32, l(base), LOW_AT, i32c(0));
                b.store(MemTy::I32, l(base), TABLE_AT, i32c(0));
                b.store(MemTy::I64, l(base), INDEX_AT, i64c(0));
                let first = b.bin32(BinOp::Add, l(base), i32c(HEADER));
                b.assign(rows, Expr::Op(l(first)));
                fill_rows(b, &parts, first, n, p);
            });
            b.assign(outs[*k], Expr::Op(l(rows)));
            b.assign(outs[*k + 1], Expr::Op(l(n)));
            *k += 2;
        }
        Ty::Opt(t) if t.has_niche() => decode(b, *t, outs, k, p),
        Ty::Opt(t) => {
            let v = b.load(MemTy::U8, l(p), 0);
            advance(b, p, 1);
            let tag = outs[*k];
            b.assign(tag, Expr::Bin(BinOp::Ne, ValTy::I32, l(v), i32c(0)));
            *k += 1;
            let start = *k;
            b.if_(l(tag), |b| {
                let mut inner = start;
                decode(b, *t, outs, &mut inner, p);
            });
            *k = start + flat(*t).len();
        }
        other => *k += flat(other).len(),
    }
}

/// A trait value's bytes and their length: as they are when it holds bytes, or made
/// from its struct's cells when a kept data row decoded it (its length cell
/// `-(offer + 1)`, its bytes cell the cells; [`crate::codec::DATA_BYTES`])
/// [lists-seams S3].
fn trait_bytes(b: &mut FnBuilder, t: u16, bytes: Local, n: Local) -> (Local, Local) {
    let (at, len) = (b.local(ValTy::I32), b.local(ValTy::I32));
    b.assign(at, Expr::Op(l(bytes)));
    b.assign(len, Expr::Op(l(n)));
    let decoded = b.bin32(BinOp::LtS, l(n), i32c(0));
    b.if_(l(decoded), |b| {
        let offer = b.bin32(BinOp::Sub, i32c(-1), l(n));
        let r = b.call_fn(
            &format!("{}{t}", crate::codec::DATA_BYTES),
            vec![l(offer), l(bytes)],
            &[ValTy::I32, ValTy::I32],
        );
        b.assign(at, Expr::Op(l(r[0])));
        b.assign(len, Expr::Op(l(r[1])));
    });
    (at, len)
}

fn put_zigzag32(b: &mut FnBuilder, p: Local, v: Local) {
    let v = b.un(UnOp::ExtendS, ValTy::I32, l(v));
    let dbl = b.bin64(BinOp::Shl, l(v), i64c(1));
    let sign = b.bin64(BinOp::ShrS, l(v), i64c(63));
    let zz = b.bin64(BinOp::Xor, l(dbl), l(sign));
    put_varint(b, p, l(zz));
}

/// A zigzag varint at `p` as the low 32 bits of an `i64` (the high ones zero).
fn read_zigzag32(b: &mut FnBuilder, p: Local) -> Local {
    let u = read_varint(b, p);
    let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
    let low = b.bin64(BinOp::And, l(u), i64c(1));
    let mask = b.bin64(BinOp::Sub, i64c(0), l(low));
    let v = b.bin64(BinOp::Xor, l(half), l(mask));
    b.bin64(BinOp::And, l(v), i64c(0xFFFF_FFFF))
}

/// A thing on the wire, the same whatever either side's width [lists-seams S2]:
/// postcard's enum of the engine's two lasting forms, `0` an entity's (its handle,
/// its offer, its lasting id) and `1` a block cell's (its handle, its offer, the
/// world's two halves, then `x`, `y` and `z` as zigzag varints). A mod whose things
/// are narrow (`[handle, lasting id, offer]`) writes only the first; a wide one
/// (`[handle, offer, id or world high, world low, x and y, z with bit 32 for a
/// cell]`, [`patina_ir::lower::wide_things`]) either.
fn encode_thing(b: &mut FnBuilder, v: &[Local], p: Local) {
    if !patina_ir::lower::wide_things() {
        put_varint(b, p, i64c(0));
        put_varint(b, p, l(v[0]));
        put_varint(b, p, l(v[2]));
        put_varint(b, p, l(v[1]));
        return;
    }
    let flag = b.bin64(BinOp::ShrU, l(v[5]), i64c(32));
    let cell = b.bin64(BinOp::Ne, l(flag), i64c(0));
    let (handle, offer, a, lo, xy, zc) = (v[0], v[1], v[2], v[3], v[4], v[5]);
    b.if_else(
        l(cell),
        |b| {
            put_varint(b, p, i64c(1));
            put_varint(b, p, l(handle));
            put_varint(b, p, l(offer));
            put_varint(b, p, l(a));
            put_varint(b, p, l(lo));
            let x = b.un(UnOp::Wrap, ValTy::I64, l(xy));
            put_zigzag32(b, p, x);
            let y = b.bin64(BinOp::ShrU, l(xy), i64c(32));
            let y = b.un(UnOp::Wrap, ValTy::I64, l(y));
            put_zigzag32(b, p, y);
            let z = b.un(UnOp::Wrap, ValTy::I64, l(zc));
            put_zigzag32(b, p, z);
        },
        |b| {
            put_varint(b, p, i64c(0));
            put_varint(b, p, l(handle));
            put_varint(b, p, l(offer));
            put_varint(b, p, l(a));
        },
    );
}

/// [`encode_thing`]'s other half, into this side's width. A narrow side keeps a
/// block cell's handle and offer, which are what a call on it uses, and no lasting
/// id (it never keeps a thing past the tick).
fn decode_thing(b: &mut FnBuilder, outs: &[Local], p: Local) {
    let case = read_varint32(b, p);
    let handle = read_varint(b, p);
    let offer = read_varint(b, p);
    let block = b.bin32(BinOp::Ne, l(case), i32c(0));
    if !patina_ir::lower::wide_things() {
        let (o_handle, o_id, o_offer) = (outs[0], outs[1], outs[2]);
        b.assign(o_handle, Expr::Op(l(handle)));
        b.assign(o_offer, Expr::Op(l(offer)));
        b.assign(o_id, Expr::Op(i64c(0)));
        b.if_else(
            l(block),
            |b| {
                for _ in 0..5 {
                    read_varint(b, p);
                }
            },
            |b| {
                let id = read_varint(b, p);
                b.assign(o_id, Expr::Op(l(id)));
            },
        );
        return;
    }
    let o: Vec<Local> = outs[..6].to_vec();
    b.assign(o[0], Expr::Op(l(handle)));
    b.assign(o[1], Expr::Op(l(offer)));
    for x in &o[2..] {
        b.assign(*x, Expr::Op(i64c(0)));
    }
    b.if_else(
        l(block),
        |b| {
            let hi = read_varint(b, p);
            b.assign(o[2], Expr::Op(l(hi)));
            let lo = read_varint(b, p);
            b.assign(o[3], Expr::Op(l(lo)));
            let x = read_zigzag32(b, p);
            let y = read_zigzag32(b, p);
            let y = b.bin64(BinOp::Shl, l(y), i64c(32));
            b.assign(o[4], Expr::Bin(BinOp::Or, ValTy::I64, l(x), l(y)));
            let z = read_zigzag32(b, p);
            b.assign(o[5], Expr::Bin(BinOp::Or, ValTy::I64, l(z), i64c(1 << 32)));
        },
        |b| {
            let id = read_varint(b, p);
            b.assign(o[2], Expr::Op(l(id)));
        },
    );
}

/// The bytes a value of `ty` takes on the wire: the fixed part, as [`room`] gives
/// it, and, pushed to `extra`, locals holding what is known only when it runs (a
/// text's length, a list's or a map's items, worked out by a loop) [crossmod-1].
pub fn sized(
    b: &mut FnBuilder,
    ty: Ty,
    vals: &[Local],
    k: &mut usize,
    extra: &mut Vec<Local>,
) -> i32 {
    match ty {
        Ty::List(item) => {
            let (rows, n) = (vals[*k], vals[*k + 1]);
            *k += 2;
            extra.push(rows_bytes(b, &[*item], rows, n));
            5
        }
        Ty::Map(kv) => {
            let (rows, n) = (vals[*k], vals[*k + 1]);
            *k += 2;
            extra.push(rows_bytes(b, &[kv.0, kv.1], rows, n));
            5
        }
        Ty::Struct(s) => s
            .fields
            .iter()
            .map(|(_, t)| sized(b, *t, vals, k, extra))
            .sum(),
        // A decoded trait value's bytes, made again to count them [lists-seams S3].
        Ty::Trait(t) => {
            let (_, n) = trait_bytes(b, t, vals[*k + 2], vals[*k + 3]);
            extra.push(vals[*k + 1]);
            extra.push(n);
            *k += 4;
            10
        }
        // An optional holding rows: its byte, then its value's bytes when it is
        // there, its rows counted only then (X4 batch).
        Ty::Opt(t) if !t.has_niche() && holds_rows(*t) => {
            let tag = vals[*k];
            *k += 1;
            let start = *k;
            let more = b.set(ValTy::I32, Expr::Op(i32c(0)));
            let mut fixed = 0;
            b.if_(l(tag), |b| {
                fixed = counted(b, *t, vals, start, more);
            });
            *k = start + flat(*t).len();
            extra.push(more);
            1 + fixed
        }
        // An enum's case holding rows: its case, then that case's values, its rows
        // counted only for the case it is (X4 batch).
        Ty::Payload(pl)
            if pl
                .cases
                .iter()
                .any(|(_, f)| f.iter().any(|(_, t)| holds_rows(*t))) =>
        {
            let case = vals[*k];
            *k += 1;
            let more = b.set(ValTy::I32, Expr::Op(i32c(0)));
            let mut most = 0;
            for (ci, (_, fields)) in pl.cases.iter().enumerate() {
                let start = *k;
                let width: usize = fields.iter().map(|(_, t)| flat(*t).len()).sum();
                if width > 0 {
                    let is = b.bin32(BinOp::Eq, l(case), i32c(ci as i32));
                    b.if_(l(is), |b| {
                        let mut at = start;
                        let mut fixed = 0;
                        for (_, t) in fields {
                            fixed += counted(b, *t, vals, at, more);
                            at += flat(*t).len();
                        }
                        most = most.max(fixed);
                    });
                }
                *k = start + width;
            }
            extra.push(more);
            5 + most
        }
        other => room(other, vals, k, extra),
    }
}

/// [`sized`] of the value of `ty` at `vals[at..]`, what is known only when it runs
/// added to `more`; gives the fixed part.
fn counted(b: &mut FnBuilder, ty: Ty, vals: &[Local], at: usize, more: Local) -> i32 {
    let (mut k, mut inner) = (at, Vec::new());
    let fixed = sized(b, ty, vals, &mut k, &mut inner);
    for x in inner {
        b.assign(more, Expr::Bin(BinOp::Add, ValTy::I32, l(more), l(x)));
    }
    fixed
}

/// Whether a value of `ty` holds a list or a map, whose bytes are its rows'.
fn holds_rows(ty: Ty) -> bool {
    match ty {
        Ty::List(_) | Ty::Map(_) => true,
        Ty::Opt(t) => holds_rows(*t),
        Ty::Struct(s) => s.fields.iter().any(|(_, t)| holds_rows(*t)),
        Ty::Payload(p) => p
            .cases
            .iter()
            .any(|(_, fields)| fields.iter().any(|(_, t)| holds_rows(*t))),
        _ => false,
    }
}

/// How wide a row of `parts` is, as a list's item or a map's key and value are kept:
/// a list's item at its stride ([`patina_ir::lower::list_stride`]: an entity's row is
/// wider than its flat values), a map's key and value as their flat values, eight
/// bytes each ([`patina_ir::lower::map_stride`]).
fn row_width(parts: &[Ty]) -> u32 {
    match parts {
        [item] => patina_ir::lower::list_stride(*item),
        _ => parts.iter().map(|t| SLOT * flat(*t).len() as u32).sum(),
    }
}

fn mem_of(t: ValTy) -> MemTy {
    match t {
        ValTy::I32 => MemTy::I32,
        // A flat value is never an `f32` (only a host call's argument is).
        ValTy::F64 | ValTy::F32 => MemTy::F64,
        ValTy::I64 => MemTy::I64,
    }
}

/// For each of the `n` rows of `parts` at `rows`: each part's flat values read into
/// locals of their own, handed to `f`.
fn each_row(
    b: &mut FnBuilder,
    parts: &[Ty],
    rows: Local,
    n: Local,
    mut f: impl FnMut(&mut FnBuilder, &[Vec<Local>]),
) {
    let stride = row_width(parts) as i32;
    let row = b.set(ValTy::I32, Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut at = 0;
        let mut read = Vec::with_capacity(parts.len());
        for part in parts {
            let mut locals = Vec::new();
            for t in flat(*part) {
                locals.push(b.load(mem_of(t), l(row), at));
                at += SLOT;
            }
            read.push(locals);
        }
        f(b, &read);
        b.assign(row, Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
}

/// Read `n` rows of `parts` from the wire at `p` into the rows at `rows`. A slot
/// holding less than eight bytes is zeroed first, as a map's key is compared whole,
/// and so is what a row holds past its values (an entity row's component, which a
/// list of entities never reads) [lists-seams S1].
fn fill_rows(b: &mut FnBuilder, parts: &[Ty], rows: Local, n: Local, p: Local) {
    let stride = row_width(parts) as i32;
    let row = b.set(ValTy::I32, Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut at = 0;
        for part in parts {
            let types = flat(*part);
            let outs: Vec<Local> = types.iter().map(|t| b.local(*t)).collect();
            decode(b, *part, &outs, &mut 0, p);
            for (t, v) in types.iter().zip(&outs) {
                if *t != ValTy::I64 && *t != ValTy::F64 {
                    b.store(MemTy::I64, l(row), at, i64c(0));
                }
                b.store(mem_of(*t), l(row), at, l(*v));
                at += SLOT;
            }
        }
        while at < stride as u32 {
            b.store(MemTy::I64, l(row), at, i64c(0));
            at += SLOT;
        }
        b.assign(row, Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
}

/// The bytes `n` rows of `parts` take on the wire: each part's, worked out row by
/// row ([`sized`]), and five for the count.
fn rows_bytes(b: &mut FnBuilder, parts: &[Ty], rows: Local, n: Local) -> Local {
    let size = b.set(ValTy::I32, Expr::Op(i32c(0)));
    each_row(b, parts, rows, n, |b, read| {
        for (part, locals) in parts.iter().zip(read) {
            let mut extra = Vec::new();
            let fixed = sized(b, *part, locals, &mut 0, &mut extra);
            b.assign(
                size,
                Expr::Bin(BinOp::Add, ValTy::I32, l(size), i32c(fixed)),
            );
            for x in extra {
                b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(x)));
            }
        }
    });
    size
}

/// Each case's summed value, by its place among the case's values (`None`: the
/// case sums nothing): `picked_up(kind: Item, sum amount: int)` sums its second
/// [rung 13, E4].
pub type CaseSums = [Option<usize>];

/// [`encode`] of an enum value whose cases may sum, leaving the summed value out:
/// a summed raise carries it apart from the bytes, and equal bytes merge. Returns
/// whether the value's case sums and the summed value (0 when it doesn't).
pub fn encode_summed(
    b: &mut FnBuilder,
    ty: Ty,
    vals: &[Local],
    k: &mut usize,
    p: Local,
    sums: &CaseSums,
) -> (Local, Local) {
    let summed = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let sum = b.set(ValTy::I64, Expr::Op(i64c(0)));
    let Ty::Payload(pl) = ty else {
        encode(b, ty, vals, k, p);
        return (summed, sum);
    };
    let case = vals[*k];
    *k += 1;
    let case64 = b.un(UnOp::ExtendU, ValTy::I32, l(case));
    put_varint(b, p, l(case64));
    for (ci, (_, fields)) in pl.cases.iter().enumerate() {
        let start = *k;
        let width: usize = fields.iter().map(|(_, t)| flat(*t).len()).sum();
        let summed_field = sums.get(ci).copied().flatten();
        if width > 0 {
            let is = b.bin32(BinOp::Eq, l(case), i32c(ci as i32));
            b.if_(l(is), |b| {
                let mut inner = start;
                for (fi, (_, t)) in fields.iter().enumerate() {
                    if Some(fi) == summed_field {
                        b.assign(summed, Expr::Op(i32c(1)));
                        b.assign(sum, Expr::Op(l(vals[inner])));
                        inner += 1;
                        continue;
                    }
                    encode(b, *t, vals, &mut inner, p);
                }
            });
        }
        *k = start + width;
    }
    (summed, sum)
}

/// [`decode`] of an enum value whose cases may sum: when `at` is not 0 the record
/// was summed, its total the `i64` at `at`, and the bytes lack the summed value,
/// which takes the total.
pub fn decode_summed(
    b: &mut FnBuilder,
    ty: Ty,
    outs: &[Local],
    k: &mut usize,
    p: Local,
    sums: &CaseSums,
    at: Local,
) {
    let Ty::Payload(pl) = ty else {
        decode(b, ty, outs, k, p);
        return;
    };
    let v = read_varint(b, p);
    let case = outs[*k];
    b.assign(case, Expr::Un(UnOp::Wrap, ValTy::I64, l(v)));
    *k += 1;
    for (ci, (_, fields)) in pl.cases.iter().enumerate() {
        let start = *k;
        let width: usize = fields.iter().map(|(_, t)| flat(*t).len()).sum();
        let summed_field = sums.get(ci).copied().flatten();
        if width > 0 {
            let is = b.bin32(BinOp::Eq, l(case), i32c(ci as i32));
            b.if_(l(is), |b| {
                let mut inner = start;
                for (fi, (_, t)) in fields.iter().enumerate() {
                    if Some(fi) == summed_field {
                        let out = outs[inner];
                        b.if_else(
                            l(at),
                            |b| {
                                let total = b.load(MemTy::I64, l(at), 0);
                                b.assign(out, Expr::Op(l(total)));
                            },
                            |b| {
                                let mut one = inner;
                                decode(b, *t, outs, &mut one, p);
                            },
                        );
                        inner += 1;
                        continue;
                    }
                    decode(b, *t, outs, &mut inner, p);
                }
            });
        }
        *k = start + width;
    }
}

/// How a type is spelled in a trait's shape: its structure all the way down, so
/// two mods agree on the bytes exactly when they agree on this. A struct is its
/// fields and an enum its cases with their values, each by name and in order:
/// adding a case to an enum a function takes changes the shape.
pub fn spell(ty: Ty, prelude: &patina_sema::HostPrelude) -> String {
    let fields = |fields: &[(String, Ty)]| {
        fields
            .iter()
            .map(|(n, t)| format!("{n}:{}", spell(*t, prelude)))
            .collect::<Vec<_>>()
            .join(",")
    };
    // A type by its name as its own mod declares it: the mod holds a dependency's
    // type whose name another also has as `beltworks.Speed`, and both sides of a call
    // spell it alike [X1].
    let bare = patina_sema::HostPrelude::bare;
    match ty {
        Ty::Struct(s) => format!("struct {}{{{}}}", bare(&s.name), fields(&s.fields)),
        Ty::Payload(p) => format!(
            "enum {}{{{}}}",
            bare(&p.name),
            p.cases
                .iter()
                .map(|(c, values)| format!("{c}({})", fields(values)))
                .collect::<Vec<_>>()
                .join(",")
        ),
        Ty::Enum(e) => match prelude.enums.get(e as usize) {
            Some(sig) => format!("enum {}{{{}}}", bare(&sig.name), sig.cases.join(",")),
            None => "enum ?".into(),
        },
        Ty::Host(h) => prelude.type_name(h.id),
        Ty::Opt(t) => format!("{}?", spell(*t, prelude)),
        Ty::List(t) => format!("[{}]", spell(*t, prelude)),
        Ty::Map(kv) => format!("[{}:{}]", spell(kv.0, prelude), spell(kv.1, prelude)),
        // A thing by its trait's key, as a search names it [lists-seams S2].
        Ty::Thing(t) => format!("thing {}", crate::offers::trait_key(prelude, t)),
        Ty::Trait(t) => format!("trait {}", crate::offers::trait_key(prelude, t)),
        other => other.to_string(),
    }
}
