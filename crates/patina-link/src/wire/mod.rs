//! Values across a call between mods: the arguments and the result of a function a
//! trait promises [X3, X4].
//!
//! The host carries them as bytes it never reads; caller and callee agree on what they
//! are by the function's signature ([`spell`]). The bytes are **patina-wire 1**, the
//! value encoding the core publishes (`docs/reference/value-encoding.md`), so a mod
//! built by another toolchain writes and reads them with the `patina-wire` crate:
//! every row here is built from that specification's primitives (`prim.rs`), and
//! `tests/wire_agrees.rs` runs this module's code against the crate on random values.
//!
//! In short: a whole number is a zigzag varint, a float or a quantity eight bytes, a
//! bool one byte, an enum's case a varint (followed, for a case with values, by that
//! case's values and no other's), a string its length and bytes (a `text` too: its
//! message's bytes, a `pub fn`'s argument or result; rung 18, V), a struct its fields
//! in order, a list its length then each item, and a map its length then each entry's
//! key and value in order; each side builds its own rows from them [crossmod-1], a
//! list of entities at an entity row's width [lists-seams S1]. A `T?` is its `T` when
//! `T` has a value it never takes, else a tag byte then its value [K2g].
//!
//! What the specification leaves to a host: a host's own value types are written as
//! its profile's `wire` says (`host.rs`: Manifold's point, block position and item
//! stack); an entity is its handle and its lasting id as two varints, and a unique
//! value (an amount, a stack) the handle the run holds it by, which the callee holds
//! from then on. In a call to a `pub fn` a thing is the engine's reference to it
//! ([`encode_thing`]), and a struct's trait value its struct's name and its bytes,
//! each a length and bytes [lists-seams S2, S3].
//!
//! Only what a `pub` trait's functions may take and give is here
//! (`HostPrelude::crosses`), and what a unit's event may carry besides
//! (`HostPrelude::carries`: an asset, as its key's text, and a player); the
//! checker refuses the rest where it is written.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::SLOT;
use patina_ir::lower::flat;
use patina_ir::{BinOp, Expr, Inst, Local, MemTy, UnOp, ValTy, runtime};
use patina_sema::{Repr, Ty};

use crate::codec::{read_varint, read_varint32};

mod host;
mod prim;
mod rows;
pub mod spell;

use prim::*;
pub use rows::*;

/// The most bytes the fixed part of a value of `ty` takes: everything but the
/// bytes of its text, whose lengths are the locals pushed to `texts` (from `vals`,
/// the value's flat locals starting at `*k`).
pub fn room(ty: Ty, vals: &[Local], k: &mut usize, texts: &mut Vec<Local>) -> i32 {
    match ty {
        Ty::Int => {
            *k += 1;
            VARINT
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
            FLOAT
        }
        Ty::Bool => {
            *k += 1;
            BOOL
        }
        Ty::Enum(_) => {
            *k += 1;
            VARINT32
        }
        // Text, and an asset by its key [H2]: a length, counted at its widest.
        Ty::Str | Ty::Text => {
            texts.push(vals[*k + 1]);
            *k += 2;
            VARINT
        }
        Ty::Host(h) if h.repr == Repr::Asset => {
            texts.push(vals[*k + 1]);
            *k += 2;
            VARINT
        }
        t if t.is_carrier() => {
            *k += 2;
            2 * VARINT
        }
        // A player: their peer, lasting id (high, low), and body (handle, lasting
        // id), five varints. Only a unit's event carries one [H2].
        t if t.is_narrowed() => {
            *k += 5;
            5 * VARINT
        }
        // A thing: its case, handle and offer, then the entity's lasting id or the
        // cell's world and place, eight varints at most [lists-seams S2].
        Ty::Thing(_) => {
            *k += flat(ty).len();
            8 * VARINT
        }
        // A trait value held as bytes: its struct's name, then its bytes, each a
        // length and bytes. [`sized`] gives a decoded one's [lists-seams S3]. Keyed
        // as it crosses, it may grow by its key's namespace and a length.
        Ty::Trait(_) => {
            texts.push(vals[*k + 1]);
            texts.push(vals[*k + 3]);
            *k += 4;
            2 * VARINT32 + key_room()
        }
        Ty::Struct(s) => s.fields.iter().map(|(_, t)| room(*t, vals, k, texts)).sum(),
        Ty::Payload(p) => {
            *k += 1;
            VARINT32
                + p.cases
                    .iter()
                    .map(|(_, fields)| {
                        fields
                            .iter()
                            .map(|(_, t)| room(*t, vals, k, texts))
                            .sum::<i32>()
                    })
                    .sum::<i32>()
        }
        // A host's own value, as its profile's `wire` says.
        Ty::Host(h) if host::wired(h.repr) => match h.repr.layout() {
            Some(layout) => host::room(&layout, vals, k, texts),
            None => 0,
        },
        // A placed thing, by its lasting id; `none` of one is 0 [K2g]. A handle the
        // profile names `crossing`, by its value [O6].
        Ty::Host(h) if matches!(h.repr, Repr::Placed | Repr::Handle) => {
            *k += 1;
            VARINT
        }
        // A `T?`: one whose `T` has a value it never takes is a `T`; any other says
        // whether it is there, then its value [K2g].
        Ty::Opt(t) if t.has_niche() => room(*t, vals, k, texts),
        Ty::Opt(t) => {
            *k += 1;
            TAG + room(*t, vals, k, texts)
        }
        // A unique value: the handle the run holds it by [X4; rung 13].
        Ty::Conserved(_) => {
            *k += 1;
            VARINT32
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
            put_int(b, p, vals[*k]);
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
            put_float(b, p, vals[*k]);
            *k += 1;
        }
        Ty::Bool => {
            put_bool(b, p, vals[*k]);
            *k += 1;
        }
        Ty::Enum(_) => {
            put_varint32(b, p, vals[*k]);
            *k += 1;
        }
        Ty::Str | Ty::Text => {
            put_text(b, p, vals[*k], vals[*k + 1]);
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
            let [name, nlen, bytes, n] = keyed_trait(b, t, [name, nlen, bytes, n]);
            for (at, len) in [(name, nlen), (bytes, n)] {
                put_text(b, p, at, len);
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
            put_varint32(b, p, case);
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
        // A host's own value, as its profile's `wire` says: Manifold's point,
        // block position and item stack (its handle, which the callee holds from
        // then on, then its kind's key and its count) [X4; ladder-on-base C1].
        Ty::Host(h) if host::wired(h.repr) => {
            if let Some(layout) = h.repr.layout() {
                host::encode(b, &layout, vals, k, p);
            }
        }
        // A unique value: the handle the run holds it by, a varint, which the
        // callee holds from then on [X4; rung 13].
        Ty::Conserved(_) => {
            put_varint32(b, p, vals[*k]);
            *k += 1;
        }
        // A placed thing: its lasting id, a varint [K2g]; a handle the profile names
        // `crossing`: its value [O6].
        Ty::Host(h) if matches!(h.repr, Repr::Placed | Repr::Handle) => {
            put_varint(b, p, l(vals[*k]));
            *k += 1;
        }
        // A list: its length, then each item; a map: its length, then each entry's
        // key and value, in the order they were put in [crossmod-1].
        Ty::List(item) => {
            let (rows, n) = (vals[*k], vals[*k + 1]);
            *k += 2;
            put_varint32(b, p, n);
            each_row(b, &[*item], rows, n, |b, parts| {
                encode(b, *item, &parts[0], &mut 0, p);
            });
        }
        Ty::Map(kv) => {
            let (key, value) = (kv.0, kv.1);
            let (rows, n) = (vals[*k], vals[*k + 1]);
            *k += 2;
            put_varint32(b, p, n);
            each_row(b, &[key, value], rows, n, |b, parts| {
                encode(b, key, &parts[0], &mut 0, p);
                encode(b, value, &parts[1], &mut 0, p);
            });
        }
        Ty::Opt(t) if t.has_niche() => encode(b, *t, vals, k, p),
        // A byte saying whether it is there, then its value when it is [K2g].
        Ty::Opt(t) => {
            let tag = vals[*k];
            put_tag(b, p, tag);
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
            get_int(b, p, outs[*k]);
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
            get_float(b, p, outs[*k]);
            *k += 1;
        }
        Ty::Bool => {
            get_bool(b, p, outs[*k]);
            *k += 1;
        }
        Ty::Enum(_) => {
            get_varint32(b, p, outs[*k]);
            *k += 1;
        }
        Ty::Str | Ty::Text => {
            get_text(b, p, outs[*k], outs[*k + 1]);
            *k += 2;
        }
        Ty::Host(h) if h.repr == Repr::Asset => decode(b, Ty::Str, outs, k, p),
        t if t.is_carrier() => {
            get_varint(b, p, outs[*k]);
            get_varint(b, p, outs[*k + 1]);
            *k += 2;
        }
        t if t.is_narrowed() => {
            for i in 0..5 {
                get_varint(b, p, outs[*k + i]);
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
                get_text(b, p, outs[*k + j], outs[*k + j + 1]);
            }
            *k += 4;
        }
        Ty::Struct(s) => {
            for (_, t) in &s.fields {
                decode(b, *t, outs, k, p);
            }
        }
        Ty::Payload(pl) => {
            let case = outs[*k];
            get_varint32(b, p, case);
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
        Ty::Host(h) if host::wired(h.repr) => {
            if let Some(layout) = h.repr.layout() {
                host::decode(b, &layout, outs, k, p);
            }
        }
        Ty::Conserved(_) => {
            get_varint32(b, p, outs[*k]);
            *k += 1;
        }
        Ty::Host(h) if matches!(h.repr, Repr::Placed | Repr::Handle) => {
            get_varint(b, p, outs[*k]);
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
            let tag = outs[*k];
            get_tag(b, p, tag);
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

thread_local! {
    static KEYED: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

/// `f`, with the trait values the mod being built writes to another mod keyed
/// ([`patina_ir::TRAIT_KEY`]) when `longest` is some: the most bytes a key's
/// namespace and its `::` add to a name [stage 39].
pub fn with_keyed_traits<R>(longest: Option<usize>, f: impl FnOnce() -> R) -> R {
    let before = KEYED.with(|k| k.replace(longest.map(|n| n as i32)));
    let out = f();
    KEYED.with(|k| k.set(before));
    out
}

/// The most bytes keying a trait value adds: its name's namespace, and its bytes'
/// length.
fn key_room() -> i32 {
    KEYED.with(|k| k.get()).map_or(0, |n| n + VARINT32)
}

/// A trait value's name and bytes as they cross to another mod: keyed, on a host
/// that keys them ([`with_keyed_traits`]), else as they are.
fn keyed_trait(b: &mut FnBuilder, t: u16, v: [Local; 4]) -> [Local; 4] {
    if KEYED.with(|k| k.get()).is_none() {
        return v;
    }
    let r = b.call_fn(
        &format!("{}{t}", patina_ir::TRAIT_KEY),
        v.iter().map(|x| l(*x)).collect(),
        &[ValTy::I32; 4],
    );
    [r[0], r[1], r[2], r[3]]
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
    let on_cell = b.bin32(BinOp::Ne, l(case), i32c(0));
    if !patina_ir::lower::wide_things() {
        let (o_handle, o_id, o_offer) = (outs[0], outs[1], outs[2]);
        b.assign(o_handle, Expr::Op(l(handle)));
        b.assign(o_offer, Expr::Op(l(offer)));
        b.assign(o_id, Expr::Op(i64c(0)));
        b.if_else(
            l(on_cell),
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
        l(on_cell),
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
            10 + key_room()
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
