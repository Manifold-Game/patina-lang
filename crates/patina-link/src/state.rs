//! A unit's state as bytes: its vars, encoded out of its frame after a run and
//! decoded into a fresh frame before the next.
//!
//! A host that runs a module for a long time can't let the module's memory grow with
//! every call, and the language's memory is scratch: a frame's strings, lists and
//! maps live in the call's heap. So a backend that keeps a unit's state between calls
//! keeps it as these bytes, and resets the heap after each call. Where the bytes live
//! is the backend's: the generic backend keeps a singleton host's in a kept region
//! of the module's memory, and hands an instance host's to the host
//! ([`crate::generic`]).
//!
//! The format is the postcard of the cell codecs ([`crate::codec`]), var after var in
//! the unit's order, after eight bytes that name the unit's shape ([`shape_hash`]):
//! bytes written by another shape of the unit (a script edited since) don't decode,
//! and the frame keeps its starting values. Settings aren't kept: code can't change
//! them, so a fresh frame has them.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::{FrameLayout, SLOT, Stored, stored};
use patina_ir::{BinOp, Function, Local, MemTy, UnOp, ValTy, runtime};
use patina_sema::{Repr, Ty, UnitSig};

use crate::codec::{
    VARINT_WRITE, advance, cells_size, decode_cells, decode_list, decode_map, encode_cells,
    encode_map, encode_rows, map_size, read_varint, read_varint32, rows_size,
};

/// The eight bytes the state of `unit` starts with: a hash of its name and each
/// var's name and type, in order (FNV-1a). Two builds of a unit whose vars are the
/// same read each other's state.
pub fn shape_hash(unit: &UnitSig) -> u64 {
    let mut text = unit.name.clone();
    for v in &unit.vars {
        text.push_str(&format!("\n{}: {}", v.name, v.ty));
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        h ^= u64::from(byte);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Whether a var of type `ty` can be kept as bytes, or why not.
pub fn keepable(ty: Ty) -> Result<(), String> {
    if top_flat(ty).is_some() || nested_keepable(ty) {
        Ok(())
    } else {
        Err(format!(
            "a var of type `{ty}` can't be kept between runs by this backend: it keeps \
             numbers, quantities, bools, strings, enums, structs, entities, optionals, \
             lists and maps of these, and host handles and vectors"
        ))
    }
}

/// That every var of `units` can be kept, or the first that can't, named.
pub fn check(units: &[UnitSig]) -> Result<(), String> {
    for u in units {
        for v in &u.vars {
            keepable(v.ty).map_err(|e| format!("`{}.{}`: {e}", u.name, v.name))?;
        }
    }
    Ok(())
}

/// A host vector the cell codecs don't know by name, kept here slot by slot when a
/// var holds it: its slots, every one a float or a whole number.
fn top_flat(ty: Ty) -> Option<Vec<ValTy>> {
    let Ty::Host(h) = ty else { return None };
    let layout = h.repr.layout()?;
    if layout.unique || nested_keepable(ty) {
        return None;
    }
    let slots = patina_ir::lower::flat(ty);
    slots
        .iter()
        .all(|t| matches!(t, ValTy::F64 | ValTy::I64))
        .then_some(slots)
}

/// Whether the cell codecs keep a value of type `ty`, wherever it stands.
fn nested_keepable(ty: Ty) -> bool {
    match ty {
        Ty::Int
        | Ty::Float
        | Ty::Bool
        | Ty::Str
        | Ty::Text
        | Ty::Enum(_)
        | Ty::Moment
        | Ty::Task
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate
        | Ty::Squared(_) => true,
        // An entity, kept as its handle and lasting id; the backend says what a
        // handle kept from an earlier run is now (`patina.var.entity.found`).
        t if t.is_carrier() => true,
        Ty::Host(h) => h.repr == Repr::Handle || h.repr.is_layout("point"),
        Ty::Struct(s) => !s.unique && s.fields.iter().all(|(_, t)| nested_keepable(*t)),
        Ty::Payload(p) => p
            .cases
            .iter()
            .all(|(_, fields)| fields.iter().all(|(_, t)| nested_keepable(*t))),
        Ty::Opt(t) => nested_keepable(*t),
        Ty::List(t) => nested_keepable(*t),
        Ty::Map(kv) => nested_keepable(kv.0) && nested_keepable(kv.1),
        _ => false,
    }
}

/// How a var's value is written, by its type.
enum Form {
    Map((Ty, Ty)),
    List(Ty),
    Cells,
    Flat(Vec<ValTy>),
    Plain(Stored),
}

fn form(ty: Ty) -> Form {
    match ty {
        Ty::Map(kv) => Form::Map(*kv),
        Ty::List(item) => Form::List(*item),
        t if top_flat(t).is_some() => Form::Flat(top_flat(t).unwrap_or_default()),
        t if crate::start::in_cells(t) => Form::Cells,
        t => Form::Plain(stored(t)),
    }
}

/// `name(frame) -> (bytes, len)`: the state of `unit`, whose frame is laid out as
/// `layout`, in the call's heap.
pub fn encoder(name: &str, unit: &UnitSig, layout: &FrameLayout) -> Function {
    let mut b = FnBuilder::new(name, vec![ValTy::I32], vec![ValTy::I32, ValTy::I32]);
    let f = b.param(0);
    // The most the vars take: ten bytes an int, eight a float, five an enum case,
    // one a bool, five and the bytes a string; a list's and a map's rows.
    let size = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(8)));
    for (i, v) in unit.vars.iter().enumerate() {
        let offset = layout.var(i).offset;
        let add = match form(v.ty) {
            Form::Map(kv) => l(map_size(&mut b, kv, f, offset)),
            Form::List(item) => {
                let rows = b.load(MemTy::I32, l(f), offset);
                let n = b.load(MemTy::I32, l(f), offset + 4);
                l(rows_size(&mut b, item, rows, n))
            }
            Form::Cells => l(cells_size(&mut b, v.ty, f, offset, &mut 0)),
            Form::Flat(slots) => i32c(10 * slots.len() as i32),
            Form::Plain(Stored::Bytes) => {
                let n = b.load(MemTy::I32, l(f), offset + 4);
                l(b.bin32(BinOp::Add, l(n), i32c(5)))
            }
            Form::Plain(_) => i32c(10),
        };
        b.assign(
            size,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(size), add),
        );
    }
    let buf = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(buf)));
    b.store(MemTy::I64, l(p), 0, i64c(shape_hash(unit) as i64));
    advance(&mut b, p, i32c(8));
    for (i, v) in unit.vars.iter().enumerate() {
        encode_var(&mut b, v.ty, p, f, layout.var(i).offset);
    }
    let len = b.bin32(BinOp::Sub, l(p), l(buf));
    b.ret(vec![l(buf), l(len)]);
    b.finish()
}

/// One var's value at `offset` of frame `f`, written at `p`.
fn encode_var(b: &mut FnBuilder, ty: Ty, p: Local, f: Local, offset: u32) {
    match form(ty) {
        Form::Map(kv) => encode_map(b, kv, p, f, offset),
        Form::List(item) => {
            let rows = b.load(MemTy::I32, l(f), offset);
            let n = b.load(MemTy::I32, l(f), offset + 4);
            encode_rows(b, item, p, rows, n, None);
        }
        Form::Cells => encode_cells(b, ty, p, f, offset, &mut 0),
        Form::Flat(slots) => {
            for (k, t) in slots.iter().enumerate() {
                let at = offset + SLOT * k as u32;
                match t {
                    ValTy::F64 => write_f64(b, p, f, at),
                    _ => write_i64(b, p, f, at),
                }
            }
        }
        Form::Plain(Stored::I64) => write_i64(b, p, f, offset),
        Form::Plain(Stored::F64) => write_f64(b, p, f, offset),
        Form::Plain(Stored::I32) => {
            let v = b.load(MemTy::I32, l(f), offset);
            let v64 = b.un(UnOp::ExtendU, ValTy::I32, l(v));
            write_varint(b, p, v64);
        }
        Form::Plain(Stored::Bytes) => {
            let ptr = b.load(MemTy::I32, l(f), offset);
            let n = b.load(MemTy::I32, l(f), offset + 4);
            let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
            write_varint(b, p, n64);
            b.emit(patina_ir::Inst::Copy {
                dst: l(p),
                src: l(ptr),
                len: l(n),
            });
            advance(b, p, l(n));
        }
        Form::Plain(Stored::Cells(_)) => unreachable!("cells travel in the cell format"),
    }
}

fn write_varint(b: &mut FnBuilder, p: Local, v: Local) {
    let next = b.call_fn(VARINT_WRITE, vec![l(p), l(v)], &[ValTy::I32])[0];
    b.assign(p, patina_ir::Expr::Op(l(next)));
}

/// The `i64` at `at` of `f` as a zigzag varint.
fn write_i64(b: &mut FnBuilder, p: Local, f: Local, at: u32) {
    let v = b.load(MemTy::I64, l(f), at);
    let shl = b.bin64(BinOp::Shl, l(v), i64c(1));
    let sign = b.bin64(BinOp::ShrS, l(v), i64c(63));
    let z = b.bin64(BinOp::Xor, l(shl), l(sign));
    write_varint(b, p, z);
}

/// The `f64` at `at` of `f`, its eight bytes.
fn write_f64(b: &mut FnBuilder, p: Local, f: Local, at: u32) {
    let v = b.load(MemTy::F64, l(f), at);
    b.store(MemTy::F64, l(p), 0, l(v));
    advance(b, p, i32c(8));
}

/// `name(bytes, len, frame) -> ok`: the state of `unit`, whose frame is laid out as
/// `layout`, into the frame; 0, the frame untouched, when the bytes are of another
/// shape of the unit (or none). A text's bytes are left where they are, so the
/// bytes must outlive the run.
pub fn decoder(name: &str, unit: &UnitSig, layout: &FrameLayout) -> Function {
    let mut b = FnBuilder::new(
        name,
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let (p, n, f) = (b.param(0), b.param(1), b.param(2));
    let short = b.bin32(BinOp::LtU, l(n), i32c(8));
    b.if_(l(short), |b| b.ret(vec![i32c(0)]));
    let hash = b.load(MemTy::I64, l(p), 0);
    let other = b.bin64(BinOp::Ne, l(hash), i64c(shape_hash(unit) as i64));
    b.if_(l(other), |b| b.ret(vec![i32c(0)]));
    advance(&mut b, p, i32c(8));
    for (i, v) in unit.vars.iter().enumerate() {
        decode_var(&mut b, v.ty, p, f, layout.var(i).offset);
    }
    b.ret(vec![i32c(1)]);
    b.finish()
}

/// One var's value, read at `p` into `offset` of frame `f`.
fn decode_var(b: &mut FnBuilder, ty: Ty, p: Local, f: Local, offset: u32) {
    match form(ty) {
        Form::Map(kv) => decode_map(b, kv, p, f, offset),
        Form::List(item) => decode_list(b, item, None, p, f, offset),
        Form::Cells => decode_cells(b, ty, p, f, offset, &mut 0),
        Form::Flat(slots) => {
            for (k, t) in slots.iter().enumerate() {
                let at = offset + SLOT * k as u32;
                match t {
                    ValTy::F64 => read_f64(b, p, f, at),
                    _ => read_i64(b, p, f, at),
                }
            }
        }
        Form::Plain(Stored::I64) => read_i64(b, p, f, offset),
        Form::Plain(Stored::F64) => read_f64(b, p, f, offset),
        Form::Plain(Stored::I32) => {
            let v = read_varint32(b, p);
            b.store(MemTy::I32, l(f), offset, l(v));
        }
        Form::Plain(Stored::Bytes) => {
            let n = read_varint32(b, p);
            b.store(MemTy::I32, l(f), offset, l(p));
            b.store(MemTy::I32, l(f), offset + 4, l(n));
            advance(b, p, l(n));
        }
        Form::Plain(Stored::Cells(_)) => unreachable!("cells travel in the cell format"),
    }
}

/// A zigzag varint at `p` into the `i64` at `at` of `f`.
fn read_i64(b: &mut FnBuilder, p: Local, f: Local, at: u32) {
    let u = read_varint(b, p);
    let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
    let low = b.bin64(BinOp::And, l(u), i64c(1));
    let neg = b.bin64(BinOp::Sub, i64c(0), l(low));
    let v = b.bin64(BinOp::Xor, l(half), l(neg));
    b.store(MemTy::I64, l(f), at, l(v));
}

/// Eight bytes at `p` into the `f64` at `at` of `f`.
fn read_f64(b: &mut FnBuilder, p: Local, f: Local, at: u32) {
    let v = b.load(MemTy::F64, l(p), 0);
    advance(b, p, i32c(8));
    b.store(MemTy::F64, l(f), at, l(v));
}

/// The functions the codecs call, which a module that keeps state needs once.
pub fn runtime_fns() -> Vec<Function> {
    vec![
        crate::codec::varint_read(),
        crate::codec::varint_read_rows(),
        crate::codec::varint_write(),
    ]
}
