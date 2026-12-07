//! The primitives of `patina-wire 1` as generated code: each `put_*` writes at `p`
//! what `patina_wire::Writer`'s method of the same name writes, and each `get_*`
//! reads what `patina_wire::Reader`'s reads, advancing `p`. [`super::encode`] and
//! [`super::decode`] build every type's bytes from these alone, so the module's
//! encoding is the specification's (`docs/reference/value-encoding.md`), and the
//! agreement test (`tests/wire_agrees.rs`) runs the generated code against the
//! crate on random values.
//!
//! The lengths [`super::room`] counts are the crate's too: [`VARINT`] and the rest.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Expr, Inst, Local, MemTy, Operand, UnOp, ValTy};

use crate::codec::{VARINT_WRITE, read_varint};

/// The most bytes a varint takes ([`patina_wire::MAX_VARINT_LEN`]): an `int`, a
/// 64-bit handle, or a length counted at its widest.
pub const VARINT: i32 = patina_wire::MAX_VARINT_LEN as i32;
/// The most bytes a varint of a 32-bit value takes ([`patina_wire::CASE_MAX_LEN`]):
/// an enum's case, or a handle the run holds in 32 bits.
pub const VARINT32: i32 = patina_wire::CASE_MAX_LEN as i32;
/// A float's bytes ([`patina_wire::FLOAT_LEN`]).
pub const FLOAT: i32 = patina_wire::FLOAT_LEN as i32;
/// A bool's byte ([`patina_wire::BOOL_LEN`]).
pub const BOOL: i32 = patina_wire::BOOL_LEN as i32;
/// An optional value's tag byte ([`patina_wire::TAG_LEN`]).
pub const TAG: i32 = patina_wire::TAG_LEN as i32;

/// Move `p` on by `by` bytes.
pub(super) fn advance(b: &mut FnBuilder, p: Local, by: i32) {
    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(by)));
}

/// `Writer::varint`: an unsigned 64-bit value.
pub(super) fn put_varint(b: &mut FnBuilder, p: Local, v: Operand) {
    let next = b.call_fn(VARINT_WRITE, vec![l(p), v], &[ValTy::I32])[0];
    b.assign(p, Expr::Op(l(next)));
}

/// `Writer::varint` of a 32-bit value, zero-extended: an enum's case
/// (`Writer::case`), a length (`Writer::length`) or a handle held in 32 bits.
pub(super) fn put_varint32(b: &mut FnBuilder, p: Local, v: Local) {
    let wide = b.un(UnOp::ExtendU, ValTy::I32, l(v));
    put_varint(b, p, l(wide));
}

/// `Writer::int`: the `i64` zigzagged, `(v << 1) ^ (v >> 63)`, as a varint.
pub(super) fn put_int(b: &mut FnBuilder, p: Local, v: Local) {
    let dbl = b.bin64(BinOp::Shl, l(v), i64c(1));
    let sign = b.bin64(BinOp::ShrS, l(v), i64c(63));
    let zz = b.bin64(BinOp::Xor, l(dbl), l(sign));
    put_varint(b, p, l(zz));
}

/// `Writer::float`: eight bytes, little-endian, as wasm stores them.
pub(super) fn put_float(b: &mut FnBuilder, p: Local, v: Local) {
    b.store(MemTy::F64, l(p), 0, l(v));
    advance(b, p, FLOAT);
}

/// `Writer::bool`: one byte, 1 or 0.
pub(super) fn put_bool(b: &mut FnBuilder, p: Local, v: Local) {
    let nz = b.bin32(BinOp::Ne, l(v), i32c(0));
    b.store(MemTy::U8, l(p), 0, l(nz));
    advance(b, p, BOOL);
}

/// `Writer::text`: the length `n`, then the `n` bytes at `at`.
pub(super) fn put_text(b: &mut FnBuilder, p: Local, at: Local, n: Local) {
    put_varint32(b, p, n);
    b.emit(Inst::Copy {
        dst: l(p),
        src: l(at),
        len: l(n),
    });
    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
}

/// `Writer::tag`: one byte, the tag local's own (1 there, 0 none).
pub(super) fn put_tag(b: &mut FnBuilder, p: Local, tag: Local) {
    b.store(MemTy::U8, l(p), 0, l(tag));
    advance(b, p, TAG);
}

/// `Reader::varint` into the 64-bit `out`.
pub(super) fn get_varint(b: &mut FnBuilder, p: Local, out: Local) {
    let v = read_varint(b, p);
    b.assign(out, Expr::Op(l(v)));
}

/// `Reader::varint` into the 32-bit `out`, its low bits: a case
/// (`Reader::case`) or a handle held in 32 bits.
pub(super) fn get_varint32(b: &mut FnBuilder, p: Local, out: Local) {
    let v = read_varint(b, p);
    b.assign(out, Expr::Un(UnOp::Wrap, ValTy::I64, l(v)));
}

/// `Reader::int`: a varint, unzigzagged, `(u >> 1) ^ -(u & 1)`.
pub(super) fn get_int(b: &mut FnBuilder, p: Local, out: Local) {
    let u = read_varint(b, p);
    let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
    let low = b.bin64(BinOp::And, l(u), i64c(1));
    let mask = b.bin64(BinOp::Sub, i64c(0), l(low));
    b.assign(out, Expr::Bin(BinOp::Xor, ValTy::I64, l(half), l(mask)));
}

/// `Reader::float`.
pub(super) fn get_float(b: &mut FnBuilder, p: Local, out: Local) {
    let v = b.load(MemTy::F64, l(p), 0);
    b.assign(out, Expr::Op(l(v)));
    advance(b, p, FLOAT);
}

/// `Reader::bool`: any byte but 0 is true.
pub(super) fn get_bool(b: &mut FnBuilder, p: Local, out: Local) {
    let v = b.load(MemTy::U8, l(p), 0);
    b.assign(out, Expr::Bin(BinOp::Ne, ValTy::I32, l(v), i32c(0)));
    advance(b, p, BOOL);
}

/// `Reader::text`, in place: `at` the bytes where they are (the caller's, which
/// outlive the call) and `n` their length.
pub(super) fn get_text(b: &mut FnBuilder, p: Local, at: Local, n: Local) {
    let len = read_varint(b, p);
    b.assign(at, Expr::Op(l(p)));
    b.assign(n, Expr::Un(UnOp::Wrap, ValTy::I64, l(len)));
    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
}

/// `Reader::tag`: any byte but 0 means the value follows.
pub(super) fn get_tag(b: &mut FnBuilder, p: Local, tag: Local) {
    let v = b.load(MemTy::U8, l(p), 0);
    advance(b, p, TAG);
    b.assign(tag, Expr::Bin(BinOp::Ne, ValTy::I32, l(v), i32c(0)));
}
