//! Postcard codecs as PIR (docs/compiler-architecture.md, "Payload codecs from
//! schemas"): varints, skipping any type of a host's payload schemas (so an event
//! batch can be walked past the events no handler wants), a value's flat cells read
//! from and written to its bytes, lists' rows and maps' entries, and the data wire's
//! decoders and trait offers. A backend builds its own codecs (a host's saved parts,
//! its events) from these.

mod cells;
mod data;
pub mod data_time;
mod rows;
mod skips;

pub use cells::*;
pub use data::*;
pub use rows::*;
pub use skips::*;

use std::collections::{BTreeMap, BTreeSet};

use patina_host::schema::{Payload, Prim, Schemas, Ty as STy, TypeDef};
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Function, Inst, Local, MemTy, Operand, UnOp, ValTy, runtime};
use patina_sema::Ty;

pub const VARINT_READ: &str = "patina.pc.varint_read";
/// [`VARINT_READ`] written out a byte at a time: what the decoder of a part that
/// holds a map calls ([`varint_read_rows`]).
pub const VARINT_READ_ROWS: &str = "patina.pc.varint_read_rows";
pub const VARINT_WRITE: &str = "patina.pc.varint_write";
/// `patina.pc.unknown()`: the host sent a kind of value this compiler's host
/// description does not have; say so, then the run fails.
pub const UNKNOWN: &str = "patina.pc.unknown";

/// [`UNKNOWN`]: `reason` is the text's data and length.
pub fn unknown_fn(reason: (Operand, Operand)) -> Function {
    let mut b = FnBuilder::new(UNKNOWN, vec![], vec![]);
    b.call_fn(crate::entries::FAIL_HERE, vec![reason.0, reason.1], &[]);
    b.emit(Inst::Trap);
    b.finish()
}

/// `varint_read(p) -> (value, next)`.
pub fn varint_read() -> Function {
    let mut b = FnBuilder::new(VARINT_READ, vec![ValTy::I32], vec![ValTy::I64, ValTy::I32]);
    let p = b.param(0);
    let v = b.set(ValTy::I64, patina_ir::Expr::Op(i64c(0)));
    let shift = b.set(ValTy::I64, patina_ir::Expr::Op(i64c(0)));
    b.loop_(|b| {
        let byte = b.load(MemTy::U8, l(p), 0);
        b.assign(
            p,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)),
        );
        let low = b.bin32(BinOp::And, l(byte), i32c(0x7f));
        let low64 = b.un(UnOp::ExtendU, ValTy::I32, l(low));
        let part = b.bin64(BinOp::Shl, l(low64), l(shift));
        b.assign(
            v,
            patina_ir::Expr::Bin(BinOp::Or, ValTy::I64, l(v), l(part)),
        );
        b.assign(
            shift,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I64, l(shift), i64c(7)),
        );
        // A `u64` is at most ten bytes: bytes that never end one are not followed
        // through memory.
        let high = b.bin32(BinOp::And, l(byte), i32c(0x80));
        let more = b.bin32(BinOp::Ne, l(high), i32c(0));
        let room = b.bin64(BinOp::LtS, l(shift), i64c(70));
        let on = b.bin32(BinOp::And, l(more), l(room));
        b.emit(Inst::BrIf(l(on), 0));
        b.emit(Inst::Br(1));
    });
    b.ret(vec![l(v), l(p)]);
    b.finish()
}

/// [`VARINT_READ_ROWS`]: [`varint_read`] with no loop, each of the ten bytes a
/// `u64` may take read at its own offset, the value given back at the byte that
/// ends it. A map is read whole at every run of its component, a row's ids and
/// moments are many bytes each, and a loop's own bookkeeping was most of a byte's
/// cost; a part with no map keeps the smaller loop.
pub fn varint_read_rows() -> Function {
    let mut b = FnBuilder::new(
        VARINT_READ_ROWS,
        vec![ValTy::I32],
        vec![ValTy::I64, ValTy::I32],
    );
    let p = b.param(0);
    let v = b.set(ValTy::I64, patina_ir::Expr::Op(i64c(0)));
    for k in 0..10u32 {
        let byte = b.load(MemTy::U8, l(p), k);
        let low = b.bin32(BinOp::And, l(byte), i32c(0x7f));
        let low64 = b.un(UnOp::ExtendU, ValTy::I32, l(low));
        let part = match k {
            0 => low64,
            _ => b.bin64(BinOp::Shl, l(low64), i64c(7 * i64::from(k))),
        };
        b.assign(
            v,
            patina_ir::Expr::Bin(BinOp::Or, ValTy::I64, l(v), l(part)),
        );
        // A `u64` is at most ten bytes: the tenth ends it whatever it says.
        if k < 9 {
            let high = b.bin32(BinOp::And, l(byte), i32c(0x80));
            let last = b.un(UnOp::Eqz, ValTy::I32, l(high));
            b.if_(l(last), |b| {
                let next = b.bin32(BinOp::Add, l(p), i32c(k as i32 + 1));
                b.ret(vec![l(v), l(next)]);
            });
        }
    }
    let next = b.bin32(BinOp::Add, l(p), i32c(10));
    b.ret(vec![l(v), l(next)]);
    b.finish()
}

/// Each call of `from` in `body`, the nested ones too, made a call of `to`.
pub fn rename_calls(body: &mut [Inst], from: &str, to: &str) {
    for inst in body {
        match inst {
            Inst::Call {
                callee: patina_ir::Callee::Func(name),
                ..
            } if name == from => *name = to.to_string(),
            Inst::Block(list) | Inst::Loop(list) => rename_calls(list, from, to),
            Inst::If {
                then, otherwise, ..
            } => {
                rename_calls(then, from, to);
                rename_calls(otherwise, from, to);
            }
            _ => {}
        }
    }
}

/// `varint_write(p, value) -> next`.
pub fn varint_write() -> Function {
    let mut b = FnBuilder::new(VARINT_WRITE, vec![ValTy::I32, ValTy::I64], vec![ValTy::I32]);
    let (p, v) = (b.param(0), b.param(1));
    b.loop_(|b| {
        let low = b.bin64(BinOp::And, l(v), i64c(0x7f));
        let byte = b.un(UnOp::Wrap, ValTy::I64, l(low));
        b.assign(
            v,
            patina_ir::Expr::Bin(BinOp::ShrU, ValTy::I64, l(v), i64c(7)),
        );
        let more = b.bin64(BinOp::Ne, l(v), i64c(0));
        b.if_else(
            l(more),
            |b| {
                let marked = b.bin32(BinOp::Or, l(byte), i32c(0x80));
                b.store(MemTy::U8, l(p), 0, l(marked));
                b.assign(
                    p,
                    patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)),
                );
                // Round the loop again (the `if` is depth 0, the loop 1).
                b.emit(Inst::Br(1));
            },
            |b| {
                b.store(MemTy::U8, l(p), 0, l(byte));
                b.assign(
                    p,
                    patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)),
                );
                // Leave the loop's block.
                b.emit(Inst::Br(2));
            },
        );
    });
    b.ret(vec![l(p)]);
    b.finish()
}

/// Read a varint at `p` (advancing it) into a new local.
pub fn read_varint(b: &mut FnBuilder, p: Local) -> Local {
    let r = b.call_fn(VARINT_READ, vec![l(p)], &[ValTy::I64, ValTy::I32]);
    b.assign(p, patina_ir::Expr::Op(l(r[1])));
    r[0]
}

/// The same, as an `i32`.
pub fn read_varint32(b: &mut FnBuilder, p: Local) -> Local {
    let v = read_varint(b, p);
    b.un(UnOp::Wrap, ValTy::I64, l(v))
}

/// Move the read or write place `p` on by `by` bytes.
pub fn advance(b: &mut FnBuilder, p: Local, by: Operand) {
    b.assign(p, patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(p), by));
}

/// `decode.<part>(bytes, len, frame)`: a part's fields into the frame's slots.
/// An amount's mirror is a `U64`: a plain varint, no zigzag.
///
/// `patina.codec.short(key, len)`: fail the run saying the engine's bytes for the
/// part `key` are shorter than its declared fields. One sentence for the module,
/// with the part's key put in when a run fails.
pub const SHORT: &str = "patina.codec.short";

/// [`SHORT`], with the sentence's two halves (each a text's data and length).
pub fn short_fn(before: (Operand, Operand), after: (Operand, Operand)) -> Function {
    let mut b = FnBuilder::new(SHORT, vec![ValTy::I32, ValTy::I32], vec![]);
    b.call_fn(
        crate::entries::FAIL_JOINED,
        vec![
            before.0,
            before.1,
            l(b.param(0)),
            l(b.param(1)),
            after.0,
            after.1,
        ],
        &[],
    );
    b.ret(vec![]);
    b.finish()
}
