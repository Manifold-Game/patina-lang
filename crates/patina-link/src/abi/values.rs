//! Moving values between Patina's flat layout and the canonical ABI's, as PIR: flat
//! values to flat values ([`lower`], [`lift`]) and to and from the canonical
//! layout in memory ([`store`], [`load`]). Every function follows a [`Shape`]; the
//! code it emits is the glue of one host call.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Expr, Inst, Local, MemTy, Module, Operand, UnOp, ValTy, runtime};

use super::shape::{IntWidth, Shape};
use crate::codec::cell_mem;

/// A zero of type `t`.
pub(crate) fn zero(t: ValTy) -> Operand {
    match t {
        ValTy::I32 => i32c(0),
        ValTy::I64 => i64c(0),
        ValTy::F64 => Operand::F64(0),
        ValTy::F32 => Operand::F32(0),
    }
}

/// New locals of `tys`, each set to zero.
fn zeroed(b: &mut FnBuilder, tys: &[ValTy]) -> Vec<Local> {
    tys.iter().map(|t| b.set(*t, Expr::Op(zero(*t)))).collect()
}

fn assign_all(b: &mut FnBuilder, to: &[Local], from: Vec<Operand>) {
    for (t, v) in to.iter().zip(from) {
        b.assign(*t, Expr::Op(v));
    }
}

fn ops(ls: &[Local]) -> Vec<Operand> {
    ls.iter().map(|x| l(*x)).collect()
}

/// Trap when `v` is outside a narrow integer's range.
fn check_range(b: &mut FnBuilder, width: IntWidth, v: &Operand) {
    if let Some((lo, hi)) = width.range() {
        let below = b.bin64(BinOp::LtS, v.clone(), i64c(lo));
        let above = b.bin64(BinOp::GtS, v.clone(), i64c(hi));
        let out = b.bin32(BinOp::Or, l(below), l(above));
        b.if_(l(out), |b| b.emit(Inst::Trap));
    }
}

/// A case through a table of `u8`s (`table[case]`), or as it is when the table
/// changes nothing.
fn map_case(b: &mut FnBuilder, m: &mut Module, table: &[u32], v: Operand) -> Operand {
    if table.iter().enumerate().all(|(i, c)| *c == i as u32) {
        return v;
    }
    let bytes: Vec<u8> = table.iter().map(|c| *c as u8).collect();
    let at = m.data(bytes);
    let addr = b.bin32(BinOp::Add, Operand::Data(at), v);
    l(b.load(MemTy::U8, l(addr), 0))
}

/// A Patina `int` narrowed to a WIT integer's core value.
fn narrow(b: &mut FnBuilder, width: IntWidth, v: Operand) -> Operand {
    check_range(b, width, &v);
    match width {
        IntWidth::S64 | IntWidth::U64 => v,
        _ => l(b.un(UnOp::Wrap, ValTy::I64, v)),
    }
}

/// A WIT integer's core value widened to a Patina `int`.
fn widen(b: &mut FnBuilder, width: IntWidth, v: Operand) -> Operand {
    match width {
        IntWidth::S64 | IntWidth::U64 => v,
        IntWidth::S32 => l(b.un(UnOp::ExtendS, ValTy::I32, v)),
        IntWidth::U32 => l(b.un(UnOp::ExtendU, ValTy::I32, v)),
        IntWidth::U8 => {
            let byte = b.bin32(BinOp::And, v, i32c(0xff));
            l(b.un(UnOp::ExtendU, ValTy::I32, l(byte)))
        }
        IntWidth::S8 => {
            let up = b.bin32(BinOp::Shl, v, i32c(24));
            let down = b.bin32(BinOp::ShrS, l(up), i32c(24));
            l(b.un(UnOp::ExtendS, ValTy::I32, l(down)))
        }
    }
}

/// Patina flat values `vals` of `shape` as the canonical ABI's flat values.
pub fn lower(b: &mut FnBuilder, m: &mut Module, shape: &Shape, vals: &[Operand]) -> Vec<Operand> {
    match shape {
        Shape::Int(w) => vec![narrow(b, *w, vals[0].clone())],
        Shape::Carrier(_) => vec![vals[0].clone()],
        Shape::F64 | Shape::Str => vals.to_vec(),
        Shape::F32 => vec![l(b.un(UnOp::F64ToF32, ValTy::F64, vals[0].clone()))],
        Shape::Bool => vec![vals[0].clone()],
        Shape::Enum { to_wit, .. } => vec![map_case(b, m, to_wit, vals[0].clone())],
        Shape::Record(fields) => {
            let mut out = Vec::new();
            for f in fields {
                let n = f.shape.patina_len();
                out.extend(lower(b, m, &f.shape, &vals[f.at..f.at + n]));
            }
            out
        }
        Shape::Option { inner, niche, .. } => {
            let (present, payload) = present_of(b, niche.as_ref(), vals);
            let out = zeroed(b, &inner.canonical_flat());
            b.if_(l(present), |b| {
                let v = lower(b, m, inner, payload);
                assign_all(b, &out, v);
            });
            let mut all = vec![l(present)];
            all.extend(ops(&out));
            all
        }
        Shape::List { .. } => lower_list(b, m, shape, vals[0].clone(), vals[1].clone()),
    }
}

/// Whether a Patina `T?` is there, and its `T`'s values.
fn present_of<'v>(
    b: &mut FnBuilder,
    niche: Option<&Operand>,
    vals: &'v [Operand],
) -> (Local, &'v [Operand]) {
    match niche {
        Some(none) => {
            let p = match none {
                Operand::I64(_) => b.bin64(BinOp::Ne, vals[0].clone(), none.clone()),
                _ => b.bin32(BinOp::Ne, vals[0].clone(), none.clone()),
            };
            (p, vals)
        }
        None => {
            let p = b.set(ValTy::I32, Expr::Op(vals[0].clone()));
            (p, &vals[1..])
        }
    }
}

/// The canonical ABI's flat values `vals` of `shape` as Patina flat values.
pub fn lift(b: &mut FnBuilder, m: &mut Module, shape: &Shape, vals: &[Operand]) -> Vec<Operand> {
    match shape {
        Shape::Int(w) => vec![widen(b, *w, vals[0].clone())],
        Shape::Carrier(_) => vec![vals[0].clone(), vals[0].clone()],
        Shape::F64 | Shape::Str => vals.to_vec(),
        Shape::F32 => vec![l(b.un(UnOp::F32ToF64, ValTy::F32, vals[0].clone()))],
        Shape::Bool => vec![l(b.bin32(BinOp::Ne, vals[0].clone(), i32c(0)))],
        Shape::Enum { to_patina, .. } => vec![map_case(b, m, to_patina, vals[0].clone())],
        Shape::Record(fields) => {
            let mut out = vec![i32c(0); shape.patina_len()];
            let mut at = 0;
            for f in fields {
                let n = f.shape.canonical_flat().len();
                for (k, v) in lift(b, m, &f.shape, &vals[at..at + n])
                    .into_iter()
                    .enumerate()
                {
                    out[f.at + k] = v;
                }
                at += n;
            }
            out
        }
        Shape::Option { inner, niche, .. } => {
            let disc = vals[0].clone();
            let out = absent(b, inner, niche.as_ref());
            b.if_(disc.clone(), |b| {
                let v = lift(b, m, inner, &vals[1..]);
                assign_all(b, &out.payload, v);
            });
            out.with_flag(disc)
        }
        Shape::List { .. } => lift_list(b, m, shape, vals[0].clone(), vals[1].clone()),
    }
}

/// The locals of a Patina `T?` being built, set to none.
struct Absent {
    payload: Vec<Local>,
    flagged: bool,
}

impl Absent {
    /// Its values, with whether it is there first when `T` has no niche.
    fn with_flag(self, present: Operand) -> Vec<Operand> {
        let mut all = if self.flagged { vec![present] } else { vec![] };
        all.extend(ops(&self.payload));
        all
    }
}

fn absent(b: &mut FnBuilder, inner: &Shape, niche: Option<&Operand>) -> Absent {
    let tys = inner.patina_flat();
    match niche {
        Some(none) => {
            let t = tys[0];
            Absent {
                payload: vec![b.set(t, Expr::Op(none.clone()))],
                flagged: false,
            }
        }
        None => Absent {
            payload: zeroed(b, &tys),
            flagged: true,
        },
    }
}

/// A Patina value of `shape` written at `addr + offset` in the canonical layout.
pub fn store(
    b: &mut FnBuilder,
    m: &mut Module,
    shape: &Shape,
    addr: &Operand,
    offset: u32,
    vals: &[Operand],
) {
    match shape {
        Shape::Int(w) => {
            let v = narrow(b, *w, vals[0].clone());
            let ty = match w {
                IntWidth::S64 | IntWidth::U64 => MemTy::I64,
                IntWidth::S32 | IntWidth::U32 => MemTy::I32,
                IntWidth::S8 | IntWidth::U8 => MemTy::U8,
            };
            b.store(ty, addr.clone(), offset, v);
        }
        Shape::Carrier(_) => b.store(MemTy::I64, addr.clone(), offset, vals[0].clone()),
        Shape::F64 => b.store(MemTy::F64, addr.clone(), offset, vals[0].clone()),
        Shape::F32 => {
            let bits = b.un(UnOp::F64ToF32Bits, ValTy::F64, vals[0].clone());
            b.store(MemTy::I32, addr.clone(), offset, l(bits));
        }
        Shape::Bool => b.store(MemTy::U8, addr.clone(), offset, vals[0].clone()),
        Shape::Enum { to_wit, .. } => {
            let c = map_case(b, m, to_wit, vals[0].clone());
            b.store(MemTy::U8, addr.clone(), offset, c);
        }
        Shape::Str => {
            b.store(MemTy::I32, addr.clone(), offset, vals[0].clone());
            b.store(MemTy::I32, addr.clone(), offset + 4, vals[1].clone());
        }
        Shape::Record(fields) => {
            for f in fields {
                let n = f.shape.patina_len();
                store(
                    b,
                    m,
                    &f.shape,
                    addr,
                    offset + f.offset,
                    &vals[f.at..f.at + n],
                );
            }
        }
        Shape::Option {
            inner,
            niche,
            payload,
        } => {
            let (present, inner_vals) = present_of(b, niche.as_ref(), vals);
            b.store(MemTy::U8, addr.clone(), offset, l(present));
            b.if_(l(present), |b| {
                store(b, m, inner, addr, offset + payload, inner_vals);
            });
        }
        Shape::List { .. } => {
            let v = lower_list(b, m, shape, vals[0].clone(), vals[1].clone());
            b.store(MemTy::I32, addr.clone(), offset, v[0].clone());
            b.store(MemTy::I32, addr.clone(), offset + 4, v[1].clone());
        }
    }
}

/// A value of `shape` read from `addr + offset` in the canonical layout, as Patina
/// flat values.
pub fn load(
    b: &mut FnBuilder,
    m: &mut Module,
    shape: &Shape,
    addr: &Operand,
    offset: u32,
) -> Vec<Operand> {
    match shape {
        Shape::Int(w) => {
            let ty = match w {
                IntWidth::S64 | IntWidth::U64 => MemTy::I64,
                IntWidth::S32 | IntWidth::U32 => MemTy::I32,
                IntWidth::S8 | IntWidth::U8 => MemTy::U8,
            };
            let raw = b.load(ty, addr.clone(), offset);
            vec![widen(b, *w, l(raw))]
        }
        Shape::Carrier(_) => {
            let v = b.load(MemTy::I64, addr.clone(), offset);
            vec![l(v), l(v)]
        }
        Shape::F64 => vec![l(b.load(MemTy::F64, addr.clone(), offset))],
        Shape::F32 => {
            let bits = b.load(MemTy::I32, addr.clone(), offset);
            vec![l(b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits)))]
        }
        Shape::Bool => {
            let raw = b.load(MemTy::U8, addr.clone(), offset);
            vec![l(b.bin32(BinOp::Ne, l(raw), i32c(0)))]
        }
        Shape::Enum { to_patina, .. } => {
            let raw = b.load(MemTy::U8, addr.clone(), offset);
            vec![map_case(b, m, to_patina, l(raw))]
        }
        Shape::Str => {
            let p = b.load(MemTy::I32, addr.clone(), offset);
            let n = b.load(MemTy::I32, addr.clone(), offset + 4);
            vec![l(p), l(n)]
        }
        Shape::Record(fields) => {
            let mut out = vec![i32c(0); shape.patina_len()];
            for f in fields {
                for (k, v) in load(b, m, &f.shape, addr, offset + f.offset)
                    .into_iter()
                    .enumerate()
                {
                    out[f.at + k] = v;
                }
            }
            out
        }
        Shape::Option {
            inner,
            niche,
            payload,
        } => {
            let disc = b.load(MemTy::U8, addr.clone(), offset);
            let out = absent(b, inner, niche.as_ref());
            b.if_(l(disc), |b| {
                let v = load(b, m, inner, addr, offset + payload);
                assign_all(b, &out.payload, v);
            });
            out.with_flag(l(disc))
        }
        Shape::List { .. } => {
            let p = b.load(MemTy::I32, addr.clone(), offset);
            let n = b.load(MemTy::I32, addr.clone(), offset + 4);
            lift_list(b, m, shape, l(p), l(n))
        }
    }
}

/// Whether a list's Patina rows are its canonical elements already: one 8-byte
/// value of the same kind.
fn rows_are_elements(shape: &Shape) -> bool {
    matches!(
        shape,
        Shape::List { elem, .. }
            if matches!(**elem, Shape::Int(IntWidth::S64 | IntWidth::U64) | Shape::F64)
    )
}

/// `for i in 0..n { body(i) }`.
fn each(b: &mut FnBuilder, n: Operand, body: impl FnOnce(&mut FnBuilder, Local)) {
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), n);
        b.emit(Inst::BrIf(l(done), 1));
        body(b, i);
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
}

/// A Patina list's rows (`rows`, `n`) as a canonical list: the same memory when
/// the rows are the elements, else a copy in the canonical layout.
fn lower_list(
    b: &mut FnBuilder,
    m: &mut Module,
    shape: &Shape,
    rows: Operand,
    n: Operand,
) -> Vec<Operand> {
    let Shape::List {
        elem,
        stride,
        size,
        align,
    } = shape
    else {
        unreachable!("a list's shape")
    };
    if rows_are_elements(shape) {
        return vec![rows, n];
    }
    let bytes = b.bin32(BinOp::Mul, n.clone(), i32c(*size as i32));
    let dst = b.call_fn(
        runtime::ALLOC,
        vec![l(bytes), i32c(*align as i32)],
        &[ValTy::I32],
    )[0];
    let tys = elem.patina_flat();
    each(b, n.clone(), |b, i| {
        let row_off = b.bin32(BinOp::Mul, l(i), i32c(*stride as i32));
        let row = b.bin32(BinOp::Add, rows, l(row_off));
        let vals: Vec<Operand> = tys
            .iter()
            .enumerate()
            .map(|(k, t)| l(b.load(cell_mem(*t), l(row), 8 * k as u32)))
            .collect();
        let el_off = b.bin32(BinOp::Mul, l(i), i32c(*size as i32));
        let el = b.bin32(BinOp::Add, l(dst), l(el_off));
        store(b, m, elem, &l(el), 0, &vals);
    });
    vec![l(dst), n]
}

/// A canonical list (`ptr`, `n`) as a Patina list's rows.
fn lift_list(
    b: &mut FnBuilder,
    m: &mut Module,
    shape: &Shape,
    ptr: Operand,
    n: Operand,
) -> Vec<Operand> {
    let Shape::List {
        elem, stride, size, ..
    } = shape
    else {
        unreachable!("a list's shape")
    };
    if rows_are_elements(shape) {
        return vec![ptr, n];
    }
    let bytes = b.bin32(BinOp::Mul, n.clone(), i32c(*stride as i32));
    let rows = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
    let tys = elem.patina_flat();
    each(b, n.clone(), |b, i| {
        let el_off = b.bin32(BinOp::Mul, l(i), i32c(*size as i32));
        let el = b.bin32(BinOp::Add, ptr, l(el_off));
        let vals = load(b, m, elem, &l(el), 0);
        let row_off = b.bin32(BinOp::Mul, l(i), i32c(*stride as i32));
        let row = b.bin32(BinOp::Add, l(rows), l(row_off));
        for (k, (v, t)) in vals.into_iter().zip(&tys).enumerate() {
            b.store(cell_mem(*t), l(row), 8 * k as u32, v);
        }
    });
    vec![l(rows), n]
}
