//! A value's flat cells, read from its postcard bytes and written to them.

use super::*;

pub fn decode_cells(b: &mut FnBuilder, ty: Ty, p: Local, f: Local, offset: u32, k: &mut u32) {
    decode_cells_as(b, ty, p, f, offset, k, TraitValues::Bytes);
}

/// [`decode_cells`], its trait values kept as `traits` says.
pub fn decode_cells_as(
    b: &mut FnBuilder,
    ty: Ty,
    p: Local,
    f: Local,
    offset: u32,
    k: &mut u32,
    traits: TraitValues,
) {
    use patina_ir::frame::SLOT;
    let at = |k: u32| offset + SLOT * k;
    match ty {
        Ty::Struct(s) => {
            for (_, t) in &s.fields {
                decode_cells_as(b, *t, p, f, offset, k, traits);
            }
        }
        Ty::Host(h) if h.repr.is_layout("point") => {
            for _ in 0..3 {
                let v = b.load(MemTy::F64, l(p), 0);
                advance(b, p, i32c(8));
                b.store(MemTy::F64, l(f), at(*k), l(v));
                *k += 1;
            }
        }
        // A block's place: three whole numbers, as ints are [B6; areas].
        Ty::Host(h) if h.repr.is_layout("blockpos") => {
            for _ in 0..3 {
                decode_cells_as(b, Ty::Int, p, f, offset, k, traits);
            }
        }
        Ty::Opt(t) if t.has_niche() => {
            // `none` is the value it never takes: a tag of 0 leaves it.
            let tag = b.load(MemTy::U8, l(p), 0);
            advance(b, p, i32c(1));
            let none = patina_ir::lower::none_of(ty);
            let start = *k;
            for (j, v) in none.into_iter().enumerate() {
                let t = patina_ir::lower::flat(*t)[j];
                b.store(cell_mem(t), l(f), at(start + j as u32), v);
            }
            let mut inner_k = start;
            b.if_(l(tag), |b| {
                decode_cells_as(b, *t, p, f, offset, &mut inner_k, traits)
            });
            *k = start + patina_ir::lower::flat(*t).len() as u32;
        }
        // An entity that may not be there (the engine's `Option<EntityRef>`: a
        // handle and a lasting id, plain varints). The handle written is of the
        // run that wrote it: the entity is found again by its id, and one that is
        // gone reads as `none` [T6].
        Ty::Opt(t) if t.is_carrier() => {
            let tag = b.load(MemTy::U8, l(p), 0);
            advance(b, p, i32c(1));
            for j in 0..3 {
                let (mt, zero) = if j == 0 {
                    (MemTy::I32, i32c(0))
                } else {
                    (MemTy::I64, i64c(0))
                };
                b.store(mt, l(f), at(*k + j), zero);
            }
            let start = *k;
            b.if_(l(tag), |b| {
                let stored = read_varint(b, p);
                let id = read_varint(b, p);
                let handle = b.call_fn(
                    patina_ir::lower::task_rt::VAR_FOUND,
                    vec![l(stored), l(id)],
                    &[ValTy::I64],
                )[0];
                let there = b.bin64(BinOp::Ne, l(handle), i64c(patina_ir::lower::task_rt::GONE));
                b.if_(l(there), |b| {
                    b.store(MemTy::I32, l(f), at(start), i32c(1));
                    b.store(MemTy::I64, l(f), at(start + 1), l(handle));
                    b.store(MemTy::I64, l(f), at(start + 2), l(id));
                });
            });
            *k = start + 3;
        }
        // A thing that may be missing: `none` too when its entity is gone
        // (dec:1446-1452) [C19; lang-core-2].
        Ty::Opt(t) if matches!(*t, Ty::Thing(_)) => {
            let tag = b.load(MemTy::U8, l(p), 0);
            advance(b, p, i32c(1));
            b.store(MemTy::I32, l(f), at(*k), l(tag));
            let tag_at = *k;
            *k += 1;
            let start = *k;
            for j in 0..6 {
                b.store(MemTy::I64, l(f), at(start + j), i64c(0));
            }
            b.if_(l(tag), |b| {
                let mut inner_k = start;
                decode_cells_as(b, *t, p, f, offset, &mut inner_k, traits);
                let handle = b.load(MemTy::I64, l(f), at(start));
                let gone = b.bin64(BinOp::Eq, l(handle), i64c(patina_ir::lower::task_rt::GONE));
                b.if_(l(gone), |b| b.store(MemTy::I32, l(f), at(tag_at), i32c(0)));
            });
            *k = start + 6;
        }
        // A thing by its lasting form: its case (an entity's or a block's), its
        // offer, then the entity (found again as an entity var's is, [`GONE`] when
        // it is gone) or the cell. Its six values: handle, offer, the entity's id or
        // the world's halves, `x` and `y` in one, `z` with bit 32 for a cell
        // [C19; lang-core-2].
        //
        // [`GONE`]: patina_ir::lower::task_rt::GONE
        Ty::Thing(_) => {
            let case = read_varint32(b, p);
            let offer = read_varint(b, p);
            for j in 0..6 {
                b.store(MemTy::I64, l(f), at(*k + j), i64c(0));
            }
            b.store(MemTy::I64, l(f), at(*k + 1), l(offer));
            let start = *k;
            let entity = b.bin32(BinOp::Eq, l(case), i32c(0));
            b.if_else(
                l(entity),
                |b| {
                    let stored = read_varint(b, p);
                    let id = read_varint(b, p);
                    let handle = b.call_fn(
                        patina_ir::lower::task_rt::VAR_FOUND,
                        vec![l(stored), l(id)],
                        &[ValTy::I64],
                    )[0];
                    b.store(MemTy::I64, l(f), at(start), l(handle));
                    b.store(MemTy::I64, l(f), at(start + 2), l(id));
                },
                |b| {
                    let hi = read_varint(b, p);
                    let lo = read_varint(b, p);
                    b.store(MemTy::I64, l(f), at(start + 2), l(hi));
                    b.store(MemTy::I64, l(f), at(start + 3), l(lo));
                    let low32 = |b: &mut FnBuilder| {
                        let u = read_varint(b, p);
                        let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
                        let bit = b.bin64(BinOp::And, l(u), i64c(1));
                        let neg = b.bin64(BinOp::Sub, i64c(0), l(bit));
                        let v = b.bin64(BinOp::Xor, l(half), l(neg));
                        b.bin64(BinOp::And, l(v), i64c(0xffff_ffff))
                    };
                    let x = low32(b);
                    let y = low32(b);
                    let z = low32(b);
                    let y = b.bin64(BinOp::Shl, l(y), i64c(32));
                    let xy = b.bin64(BinOp::Or, l(x), l(y));
                    let zc = b.bin64(BinOp::Or, l(z), i64c(1 << 32));
                    b.store(MemTy::I64, l(f), at(start + 4), l(xy));
                    b.store(MemTy::I64, l(f), at(start + 5), l(zc));
                },
            );
            *k += 6;
        }
        Ty::Opt(t) => {
            let tag = b.load(MemTy::U8, l(p), 0);
            advance(b, p, i32c(1));
            b.store(MemTy::I32, l(f), at(*k), l(tag));
            *k += 1;
            let start = *k;
            // Missing: zeros.
            for (j, vt) in patina_ir::lower::flat(*t).into_iter().enumerate() {
                let zero = match vt {
                    ValTy::I32 => i32c(0),
                    ValTy::I64 => i64c(0),
                    _ => Operand::F64(0),
                };
                b.store(cell_mem(vt), l(f), at(start + j as u32), zero);
            }
            let mut inner_k = start;
            b.if_(l(tag), |b| {
                decode_cells_as(b, *t, p, f, offset, &mut inner_k, traits)
            });
            *k = start + patina_ir::lower::flat(*t).len() as u32;
        }
        Ty::Payload(pl) => {
            let case = read_varint32(b, p);
            b.store(MemTy::I32, l(f), at(*k), l(case));
            *k += 1;
            for (ci, (_, fields)) in pl.cases.iter().enumerate() {
                let start = *k;
                let width: u32 = fields
                    .iter()
                    .map(|(_, t)| patina_ir::lower::flat(*t).len() as u32)
                    .sum();
                let is = b.bin32(BinOp::Eq, l(case), i32c(ci as i32));
                let mut inner_k = start;
                b.if_(l(is), |b| {
                    for (_, t) in fields {
                        decode_cells_as(b, *t, p, f, offset, &mut inner_k, traits);
                    }
                });
                *k = start + width;
            }
        }
        // A moment is milliseconds, an `I64` [A8].
        // A team (a placed thing) is its lasting id, an int [lang-core-2]; a time of
        // day is coded as an int too [lang-core-3].
        t if (matches!(t, Ty::Int | Ty::Task | Ty::Moment) || t.is_clock())
            || matches!(t, Ty::Host(h) if matches!(h.repr, patina_sema::Repr::Placed | patina_sema::Repr::Handle)) =>
        {
            let u = read_varint(b, p);
            let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
            let low = b.bin64(BinOp::And, l(u), i64c(1));
            let neg = b.bin64(BinOp::Sub, i64c(0), l(low));
            let v = b.bin64(BinOp::Xor, l(half), l(neg));
            b.store(MemTy::I64, l(f), at(*k), l(v));
            *k += 1;
        }
        // A player is kept as their id, `{ hi, lo }`: where they are connected and
        // their body are found when code needs them (0 until then) [A5].
        t if t.is_narrowed() => {
            b.store(MemTy::I64, l(f), at(*k), i64c(0));
            for j in [1, 2] {
                let half = read_varint(b, p);
                b.store(MemTy::I64, l(f), at(*k + j), l(half));
            }
            b.store(MemTy::I64, l(f), at(*k + 3), i64c(0));
            b.store(MemTy::I64, l(f), at(*k + 4), i64c(0));
            *k += 5;
        }
        // Coins in a row: they are in the entry's cell, and the row's field is 0;
        // the run holds nothing of them [A5, A6].
        Ty::Conserved(_) => {
            read_varint(b, p);
            b.store(MemTy::I32, l(f), at(*k), i32c(0));
            *k += 1;
        }
        // A stack in a row is what it shows, `{ kind, count }`: the stack itself is
        // in the entry's cell, so the row holds no held value [A5, A6].
        Ty::Host(h) if h.repr.is_layout("stack") => {
            b.store(MemTy::I32, l(f), at(*k), i32c(0));
            let n = read_varint32(b, p);
            b.store(MemTy::I32, l(f), at(*k + 1), l(p));
            b.store(MemTy::I32, l(f), at(*k + 2), l(n));
            advance(b, p, l(n));
            let u = read_varint(b, p);
            let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
            let low = b.bin64(BinOp::And, l(u), i64c(1));
            let neg = b.bin64(BinOp::Sub, i64c(0), l(low));
            let v = b.bin64(BinOp::Xor, l(half), l(neg));
            b.store(MemTy::I64, l(f), at(*k + 3), l(v));
            *k += 4;
        }
        // A list a data record holds: its items in memory, each as a list keeps
        // its items (eight bytes a flat value), and how many [Q2; rung 13]; a
        // gone entity's row dropped [lang-core-2].
        Ty::List(item) => {
            let (base, n) = decode_rows_of_as(b, *item, p, traits);
            b.store(MemTy::I32, l(f), at(*k), l(base));
            b.store(MemTy::I32, l(f), at(*k + 1), l(n));
            *k += 2;
        }
        // A map a record, a list or a map holds: its rows, read whole [A5;
        // lang-core-2].
        Ty::Map(kv) => {
            let (rows, n) = decode_nested_map_as(b, *kv, p, traits);
            b.store(MemTy::I32, l(f), at(*k), l(rows));
            b.store(MemTy::I32, l(f), at(*k + 1), l(n));
            *k += 2;
        }
        // An entity a list holds (the engine's `EntityRef`: a handle and a lasting
        // id): found again as an entity var's is, [`GONE`] when it is gone, which
        // [`decode_rows_of`] drops [lang-core-2].
        //
        // [`GONE`]: patina_ir::lower::task_rt::GONE
        t if t.is_carrier() => {
            let stored = read_varint(b, p);
            let id = read_varint(b, p);
            let handle = b.call_fn(
                patina_ir::lower::task_rt::VAR_FOUND,
                vec![l(stored), l(id)],
                &[ValTy::I64],
            )[0];
            b.store(MemTy::I64, l(f), at(*k), l(handle));
            b.store(MemTy::I64, l(f), at(*k + 1), l(id));
            *k += 2;
        }
        // Any struct offering a trait: its name, then where its fields' bytes are
        // and how many, found by the trait's skip function (`patina.data.skip.<t>`).
        Ty::Trait(t) => {
            let nlen = read_varint32(b, p);
            b.store(MemTy::I32, l(f), at(*k), l(p));
            b.store(MemTy::I32, l(f), at(*k + 1), l(nlen));
            let name = b.set(ValTy::I32, patina_ir::Expr::Op(l(p)));
            advance(b, p, l(nlen));
            let start = b.set(ValTy::I32, patina_ir::Expr::Op(l(p)));
            let next = b.call_fn(
                &format!("{}{t}", DATA_SKIP),
                vec![l(name), l(nlen), l(p)],
                &[ValTy::I32],
            )[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            let len = b.bin32(BinOp::Sub, l(p), l(start));
            b.store(MemTy::I32, l(f), at(*k + 2), l(start));
            b.store(MemTy::I32, l(f), at(*k + 3), l(len));
            // A kept data row's: decoded now, once a revision, into its offer and
            // its struct's cells (`-(offer + 1)` in the length cell), so a call
            // through it neither compares names nor decodes [trait-values-in-data].
            // A name the mod doesn't know stays bytes: its call fails in words.
            if traits == TraitValues::Decoded {
                let r = b.call_fn(
                    &format!("{}{t}", patina_ir::DATA_OFFER),
                    vec![l(name), l(nlen), l(start), l(len)],
                    &[ValTy::I32, ValTy::I32],
                );
                let known = b.bin32(BinOp::GeS, l(r[0]), i32c(0));
                b.if_(l(known), |b| {
                    let mark = b.bin32(BinOp::Sub, i32c(-1), l(r[0]));
                    b.store(MemTy::I32, l(f), at(*k + 2), l(r[1]));
                    b.store(MemTy::I32, l(f), at(*k + 3), l(mark));
                });
            }
            *k += 4;
        }
        // Text or a key, in a cell format (an optional setting's): where its bytes
        // are in what was read, and how many [rung 13].
        t if patina_ir::frame::text_like(t) => {
            let n = read_varint32(b, p);
            b.store(MemTy::I32, l(f), at(*k), l(p));
            b.store(MemTy::I32, l(f), at(*k + 1), l(n));
            advance(b, p, l(n));
            *k += 2;
        }
        Ty::Bool => {
            let v = b.load(MemTy::U8, l(p), 0);
            advance(b, p, i32c(1));
            b.store(MemTy::I32, l(f), at(*k), l(v));
            *k += 1;
        }
        Ty::Enum(_) => {
            let v = read_varint32(b, p);
            b.store(MemTy::I32, l(f), at(*k), l(v));
            *k += 1;
        }
        // A data file's time: its text, read as a time [R8-5].
        Ty::Time if super::data_time::on() => {
            let n = read_varint32(b, p);
            let v = b.call_fn(super::data_time::READ, vec![l(p), l(n)], &[ValTy::F64])[0];
            advance(b, p, l(n));
            b.store(MemTy::F64, l(f), at(*k), l(v));
            *k += 1;
        }
        t if t.is_floating() => {
            let v = b.load(MemTy::F64, l(p), 0);
            advance(b, p, i32c(8));
            b.store(MemTy::F64, l(f), at(*k), l(v));
            *k += 1;
        }
        // Not kept in cells (the checker refuses such fields).
        _ => *k += patina_ir::lower::flat(ty).len() as u32,
    }
}

/// Write the value of type `ty` in the cells of `f` from cell `*k` of the slot at
/// `offset` at `p` (postcard), advancing `p`: [`decode_cells`]'s other half.
pub fn encode_cells(b: &mut FnBuilder, ty: Ty, p: Local, f: Local, offset: u32, k: &mut u32) {
    use patina_ir::frame::SLOT;
    let at = |k: u32| offset + SLOT * k;
    match ty {
        Ty::Struct(s) => {
            for (_, t) in &s.fields {
                encode_cells(b, *t, p, f, offset, k);
            }
        }
        Ty::Host(h) if h.repr.is_layout("point") => {
            for _ in 0..3 {
                let v = b.load(MemTy::F64, l(f), at(*k));
                b.store(MemTy::F64, l(p), 0, l(v));
                advance(b, p, i32c(8));
                *k += 1;
            }
        }
        // A block's place: three whole numbers, as ints are [B6; areas].
        Ty::Host(h) if h.repr.is_layout("blockpos") => {
            for _ in 0..3 {
                encode_cells(b, Ty::Int, p, f, offset, k);
            }
        }
        Ty::Opt(t) if t.has_niche() => {
            // There unless it holds the value its type never takes.
            let first = patina_ir::lower::flat(*t)[0];
            let none = patina_ir::lower::none_of(ty)[0].clone();
            let v = b.load(cell_mem(first), l(f), at(*k));
            let there = match first {
                ValTy::I64 => b.bin64(BinOp::Ne, l(v), none),
                _ => b.bin32(BinOp::Ne, l(v), none),
            };
            b.store(MemTy::U8, l(p), 0, l(there));
            advance(b, p, i32c(1));
            let start = *k;
            let mut inner_k = start;
            b.if_(l(there), |b| {
                encode_cells(b, *t, p, f, offset, &mut inner_k)
            });
            *k = start + patina_ir::lower::flat(*t).len() as u32;
        }
        Ty::Opt(t) => {
            let tag = b.load(MemTy::I32, l(f), at(*k));
            *k += 1;
            b.store(MemTy::U8, l(p), 0, l(tag));
            advance(b, p, i32c(1));
            let start = *k;
            let mut inner_k = start;
            b.if_(l(tag), |b| encode_cells(b, *t, p, f, offset, &mut inner_k));
            *k = start + patina_ir::lower::flat(*t).len() as u32;
        }
        Ty::Payload(pl) => {
            let case = b.load(MemTy::I32, l(f), at(*k));
            *k += 1;
            let c64 = b.un(UnOp::ExtendU, ValTy::I32, l(case));
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(c64)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            for (ci, (_, fields)) in pl.cases.iter().enumerate() {
                let start = *k;
                let width: u32 = fields
                    .iter()
                    .map(|(_, t)| patina_ir::lower::flat(*t).len() as u32)
                    .sum();
                let is = b.bin32(BinOp::Eq, l(case), i32c(ci as i32));
                let mut inner_k = start;
                b.if_(l(is), |b| {
                    for (_, t) in fields {
                        encode_cells(b, *t, p, f, offset, &mut inner_k);
                    }
                });
                *k = start + width;
            }
        }
        // A list a record or a list holds: its count, then each item [lang-core-2].
        Ty::List(item) => {
            let rows = b.load(MemTy::I32, l(f), at(*k));
            let n = b.load(MemTy::I32, l(f), at(*k + 1));
            encode_rows(b, *item, p, rows, n, None);
            *k += 2;
        }
        // A thing by its lasting form ([`decode_cells`]' other half) [C19;
        // lang-core-2].
        Ty::Thing(_) => {
            let start = *k;
            let write = |b: &mut FnBuilder, v: Local| {
                let next = b.call_fn(VARINT_WRITE, vec![l(p), l(v)], &[ValTy::I32])[0];
                b.assign(p, patina_ir::Expr::Op(l(next)));
            };
            let zc = b.load(MemTy::I64, l(f), at(start + 5));
            let flag = b.bin64(BinOp::ShrU, l(zc), i64c(32));
            let cell = b.bin64(BinOp::Ne, l(flag), i64c(0));
            let offer = b.load(MemTy::I64, l(f), at(start + 1));
            b.if_else(
                l(cell),
                |b| {
                    let one = b.set(ValTy::I64, patina_ir::Expr::Op(i64c(1)));
                    write(b, one);
                    write(b, offer);
                    let hi = b.load(MemTy::I64, l(f), at(start + 2));
                    write(b, hi);
                    let lo = b.load(MemTy::I64, l(f), at(start + 3));
                    write(b, lo);
                    let xy = b.load(MemTy::I64, l(f), at(start + 4));
                    let x = b.un(UnOp::Wrap, ValTy::I64, l(xy));
                    let x = b.un(UnOp::ExtendS, ValTy::I32, l(x));
                    write_zigzag(b, p, x);
                    let y = b.bin64(BinOp::ShrU, l(xy), i64c(32));
                    let y = b.un(UnOp::Wrap, ValTy::I64, l(y));
                    let y = b.un(UnOp::ExtendS, ValTy::I32, l(y));
                    write_zigzag(b, p, y);
                    let z = b.un(UnOp::Wrap, ValTy::I64, l(zc));
                    let z = b.un(UnOp::ExtendS, ValTy::I32, l(z));
                    write_zigzag(b, p, z);
                },
                |b| {
                    let zero = b.set(ValTy::I64, patina_ir::Expr::Op(i64c(0)));
                    write(b, zero);
                    write(b, offer);
                    let handle = b.load(MemTy::I64, l(f), at(start));
                    let kept = b.call_fn(
                        patina_ir::lower::task_rt::VAR_KEPT,
                        vec![l(handle)],
                        &[ValTy::I64],
                    )[0];
                    write(b, kept);
                    let id = b.load(MemTy::I64, l(f), at(start + 2));
                    write(b, id);
                },
            );
            *k += 6;
        }
        // A map a record, a list or a map holds: its count, then each entry's key
        // and value, written whole [A5; lang-core-2].
        Ty::Map(kv) => {
            let rows = b.load(MemTy::I32, l(f), at(*k));
            let n = b.load(MemTy::I32, l(f), at(*k + 1));
            encode_nested_map(b, *kv, p, rows, n);
            *k += 2;
        }
        // An `EntityRef`: the handle (for an entity spawned in this run, the mark
        // that says so) and the lasting id, plain varints.
        t if t.is_carrier() => {
            let handle = b.load(MemTy::I64, l(f), at(*k));
            let kept = b.call_fn(
                patina_ir::lower::task_rt::VAR_KEPT,
                vec![l(handle)],
                &[ValTy::I64],
            )[0];
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(kept)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            let id = b.load(MemTy::I64, l(f), at(*k + 1));
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(id)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            *k += 2;
        }
        // A team (a placed thing) is its lasting id, an int [lang-core-2]; a time of
        // day is coded as an int too [lang-core-3].
        t if (matches!(t, Ty::Int | Ty::Task | Ty::Moment) || t.is_clock())
            || matches!(t, Ty::Host(h) if matches!(h.repr, patina_sema::Repr::Placed | patina_sema::Repr::Handle)) =>
        {
            let v = b.load(MemTy::I64, l(f), at(*k));
            write_zigzag(b, p, v);
            *k += 1;
        }
        Ty::Conserved(_) => {
            let next = b.call_fn(VARINT_WRITE, vec![l(p), i64c(0)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            *k += 1;
        }
        t if t.is_narrowed() => {
            for j in [1, 2] {
                let half = b.load(MemTy::I64, l(f), at(*k + j));
                let next = b.call_fn(VARINT_WRITE, vec![l(p), l(half)], &[ValTy::I32])[0];
                b.assign(p, patina_ir::Expr::Op(l(next)));
            }
            *k += 5;
        }
        Ty::Host(h) if h.repr.is_layout("stack") => {
            let ptr = b.load(MemTy::I32, l(f), at(*k + 1));
            let n = b.load(MemTy::I32, l(f), at(*k + 2));
            let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(n64)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            b.emit(Inst::Copy {
                dst: l(p),
                src: l(ptr),
                len: l(n),
            });
            advance(b, p, l(n));
            let count = b.load(MemTy::I64, l(f), at(*k + 3));
            write_zigzag(b, p, count);
            *k += 4;
        }
        t if patina_ir::frame::text_like(t) => {
            let ptr = b.load(MemTy::I32, l(f), at(*k));
            let n = b.load(MemTy::I32, l(f), at(*k + 1));
            let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(n64)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            b.emit(Inst::Copy {
                dst: l(p),
                src: l(ptr),
                len: l(n),
            });
            advance(b, p, l(n));
            *k += 2;
        }
        Ty::Bool => {
            let v = b.load(MemTy::I32, l(f), at(*k));
            b.store(MemTy::U8, l(p), 0, l(v));
            advance(b, p, i32c(1));
            *k += 1;
        }
        Ty::Enum(_) => {
            let v = b.load(MemTy::I32, l(f), at(*k));
            let v64 = b.un(UnOp::ExtendU, ValTy::I32, l(v));
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(v64)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            *k += 1;
        }
        // A data file's time: as a file writes one, its text [R8-5].
        Ty::Time if super::data_time::on() => {
            let v = b.load(MemTy::F64, l(f), at(*k));
            let text = b.call_fn(
                super::data_time::WRITE,
                vec![l(v)],
                &[ValTy::I32, ValTy::I32],
            );
            let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(text[1]));
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(n64)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            b.emit(Inst::Copy {
                dst: l(p),
                src: l(text[0]),
                len: l(text[1]),
            });
            advance(b, p, l(text[1]));
            *k += 1;
        }
        t if t.is_floating() => {
            let v = b.load(MemTy::F64, l(f), at(*k));
            b.store(MemTy::F64, l(p), 0, l(v));
            advance(b, p, i32c(8));
            *k += 1;
        }
        _ => *k += patina_ir::lower::flat(ty).len() as u32,
    }
}
