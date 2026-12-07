//! A list's rows and a summed enum's cases across a call.

use super::*;

/// [`sized`] of the value of `ty` at `vals[at..]`, what is known only when it runs
/// added to `more`; gives the fixed part.
pub(super) fn counted(b: &mut FnBuilder, ty: Ty, vals: &[Local], at: usize, more: Local) -> i32 {
    let (mut k, mut inner) = (at, Vec::new());
    let fixed = sized(b, ty, vals, &mut k, &mut inner);
    for x in inner {
        b.assign(more, Expr::Bin(BinOp::Add, ValTy::I32, l(more), l(x)));
    }
    fixed
}

/// Whether a value of `ty` holds a list or a map, whose bytes are its rows'.
pub(super) fn holds_rows(ty: Ty) -> bool {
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
pub(super) fn row_width(parts: &[Ty]) -> u32 {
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
pub(super) fn each_row(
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
pub(super) fn fill_rows(b: &mut FnBuilder, parts: &[Ty], rows: Local, n: Local, p: Local) {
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
pub(super) fn rows_bytes(b: &mut FnBuilder, parts: &[Ty], rows: Local, n: Local) -> Local {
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
