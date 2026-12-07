//! A component part's codec (docs/compiler-architecture.md, "Payload codecs from
//! schemas"): its decoder into the state frame and its encoder out of it, over the
//! core's cell codecs ([`patina_link::codec`]).

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::{FrameLayout, Stored, stored};
use patina_ir::{BinOp, Function, Inst, Local, MemTy, Operand, UnOp, ValTy, runtime};
use patina_link::codec::*;
use patina_sema::{Ty, UnitSig};

use crate::decls::Part;

/// The bytes are the engine's, and must hold every declared field: bytes that end
/// early fail the run naming the part `short` (its key's data and length), where reading on
/// would take whatever follows in memory for the missing fields. Longer bytes are
/// fine: what follows the declared fields is not ours to read.
///
/// `keep_ids`: a settings part's assets are kept as their dense ids, each made its
/// key when code first reads it ([`patina_ir::ASSET_SETTING`], criterion 4's C05),
/// not all of them whenever any setting is read.
pub fn part_decoder(
    name: &str,
    c: &UnitSig,
    part: &Part,
    frame: &FrameLayout,
    asset_glue: &dyn Fn(Ty) -> Option<String>,
    short: (Operand, Operand),
    keep_ids: bool,
) -> Function {
    let keep_ids = keep_ids && part.settings;
    let mark = i32c(patina_ir::ASSET_ID_MARK);
    let mut b = FnBuilder::new(name, vec![ValTy::I32, ValTy::I32, ValTy::I32], vec![]);
    let (p, f) = (b.param(0), b.param(2));
    let end = b.bin32(BinOp::Add, l(b.param(0)), l(b.param(1)));
    // After each field: has the reading run past the end?
    let within = |b: &mut FnBuilder, p: Local| {
        let past = b.bin32(BinOp::LtU, l(end), l(p));
        b.if_(l(past), |b| {
            b.call_fn(SHORT, vec![short.0.clone(), short.1.clone()], &[]);
        });
    };
    for &i in &part.vars {
        // The field before this one was all there.
        within(&mut b, p);
        let slot = frame.slots[part.slot(c, i)];
        let (_, ty, _) = part.member(c, i);
        // A placed thing a setting points at: the engine's entity reference, this
        // session's handle and then the lasting id; code keeps the id [M1].
        if part.settings && c.settings[i].placed {
            read_varint(&mut b, p);
            let id = read_varint(&mut b, p);
            b.store(MemTy::I64, l(f), slot.offset, l(id));
            continue;
        }
        // An asset setting holds a dense id: its key comes from the host, when code
        // reads it (`keep_ids`) or now.
        if let Some(glue) = asset_glue(ty) {
            let id = read_varint32(&mut b, p);
            if keep_ids {
                b.store(MemTy::I32, l(f), slot.offset, l(id));
                b.store(MemTy::I32, l(f), slot.offset + 4, mark.clone());
                continue;
            }
            let key = b.call_fn(&glue, vec![l(id)], &[ValTy::I32, ValTy::I32]);
            // No key: the declared default stays.
            b.if_(l(key[1]), |b| {
                b.store(MemTy::I32, l(f), slot.offset, l(key[0]));
                b.store(MemTy::I32, l(f), slot.offset + 4, l(key[1]));
            });
            continue;
        }
        if let Ty::Conserved(_) = ty {
            let v = read_varint(&mut b, p);
            b.store(MemTy::I64, l(f), slot.offset, l(v));
            continue;
        }
        if let Ty::Map(kv) = ty {
            decode_map(&mut b, *kv, p, f, slot.offset);
            continue;
        }
        if let Ty::List(item) = ty {
            let glue = asset_glue(*item);
            if keep_ids && glue.is_some() {
                decode_id_list(&mut b, p, f, slot.offset);
            } else {
                decode_list(&mut b, *item, glue, p, f, slot.offset);
            }
            continue;
        }
        // An asset that may be missing: whether it is there, then its dense id,
        // whose key the host gives (the engine's `Option(AssetRef)`) [rung 13]. Its
        // cells are the tag, the key's data and its length.
        if let Ty::Opt(inner) = ty
            && let Some(glue) = asset_glue(*inner)
        {
            use patina_ir::frame::SLOT;
            let tag = b.load(MemTy::U8, l(p), 0);
            advance(&mut b, p, i32c(1));
            for k in 0..3 {
                b.store(MemTy::I32, l(f), slot.offset + SLOT * k, i32c(0));
            }
            if keep_ids {
                b.if_(l(tag), |b| {
                    let id = read_varint32(b, p);
                    b.store(MemTy::I32, l(f), slot.offset, i32c(1));
                    b.store(MemTy::I32, l(f), slot.offset + SLOT, l(id));
                    b.store(MemTy::I32, l(f), slot.offset + 2 * SLOT, mark.clone());
                });
                continue;
            }
            b.if_(l(tag), |b| {
                let id = read_varint32(b, p);
                let key = b.call_fn(&glue, vec![l(id)], &[ValTy::I32, ValTy::I32]);
                // No key: none.
                b.if_(l(key[1]), |b| {
                    b.store(MemTy::I32, l(f), slot.offset, i32c(1));
                    b.store(MemTy::I32, l(f), slot.offset + SLOT, l(key[0]));
                    b.store(MemTy::I32, l(f), slot.offset + 2 * SLOT, l(key[1]));
                });
            });
            continue;
        }
        // A place, a struct, an optional that says whether it is there, an
        // optional enum, an optional of a niche a screen reads: the cell format.
        if part.in_cells(ty) {
            let mut k = 0;
            decode_cells(&mut b, ty, p, f, slot.offset, &mut k);
            continue;
        }
        match stored(ty) {
            Stored::Cells(_) => unreachable!("cells travel in the cell format"),
            Stored::I64 => {
                let u = read_varint(&mut b, p);
                // zigzag: (u >> 1) ^ -(u & 1)
                let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
                let low = b.bin64(BinOp::And, l(u), i64c(1));
                let neg = b.bin64(BinOp::Sub, i64c(0), l(low));
                let v = b.bin64(BinOp::Xor, l(half), l(neg));
                b.store(MemTy::I64, l(f), slot.offset, l(v));
            }
            Stored::F64 => {
                let v = b.load(MemTy::F64, l(p), 0);
                advance(&mut b, p, i32c(8));
                b.store(MemTy::F64, l(f), slot.offset, l(v));
            }
            Stored::I32 if ty == Ty::Bool => {
                let v = b.load(MemTy::U8, l(p), 0);
                advance(&mut b, p, i32c(1));
                b.store(MemTy::I32, l(f), slot.offset, l(v));
            }
            Stored::I32 => {
                let v = read_varint32(&mut b, p);
                b.store(MemTy::I32, l(f), slot.offset, l(v));
            }
            Stored::Bytes => {
                let n = read_varint32(&mut b, p);
                // A length that runs past the end is not a text to keep.
                let room = b.bin32(BinOp::Sub, l(end), l(p));
                let over = b.bin32(BinOp::LtU, l(room), l(n));
                b.if_(l(over), |b| {
                    b.call_fn(SHORT, vec![short.0.clone(), short.1.clone()], &[]);
                });
                b.store(MemTy::I32, l(f), slot.offset, l(p));
                b.store(MemTy::I32, l(f), slot.offset + 4, l(n));
                advance(&mut b, p, l(n));
            }
        }
    }
    within(&mut b, p);
    b.ret(vec![]);
    b.finish()
}

/// `encode.<part>(frame) -> (bytes, len)`.
/// `too_many`: for each list var of the part, the words that fail a run whose list
/// is longer than the engine keeps [lang-core-2].
pub fn part_encoder(
    name: &str,
    c: &UnitSig,
    part: &Part,
    frame: &FrameLayout,
    too_many: &[(usize, (Operand, Operand))],
) -> Function {
    let mut b = FnBuilder::new(name, vec![ValTy::I32], vec![ValTy::I32, ValTy::I32]);
    let f = b.param(0);
    // The most the fields can take: ten bytes an int, eight a float, five an enum
    // case, one a bool, five and the bytes a string.
    let size = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    for &i in &part.vars {
        let slot = frame.slots[part.slot(c, i)];
        let (_, ty, _) = part.member(c, i);
        let add = match stored(ty) {
            _ if matches!(ty, Ty::Map(_)) => {
                let Ty::Map(kv) = ty else { unreachable!() };
                l(map_size(&mut b, *kv, f, slot.offset))
            }
            // A list kept in a var: its count, then each item [lang-core-2].
            _ if matches!(ty, Ty::List(_)) => {
                let Ty::List(item) = ty else { unreachable!() };
                let rows = b.load(MemTy::I32, l(f), slot.offset);
                let n = b.load(MemTy::I32, l(f), slot.offset + 4);
                l(rows_size(&mut b, *item, rows, n))
            }
            // Text that may be missing: its tag, its length and its bytes, its
            // length in its third cell (lang-core-1).
            Stored::Cells(n) if matches!(ty, Ty::Opt(t) if patina_ir::frame::text_like(*t)) => {
                let len = b.load(MemTy::I32, l(f), slot.offset + 2 * patina_ir::frame::SLOT);
                l(b.bin32(BinOp::Add, l(len), i32c(11 * n as i32 + 2)))
            }
            // A tag or a value per cell, at most ten bytes each.
            Stored::Cells(n) => i32c(11 * n as i32 + 2),
            // An optional enum: its tag and its case.
            _ if part.in_cells(ty) => i32c(13),
            Stored::I64 => i32c(10),
            Stored::F64 => i32c(8),
            Stored::I32 => i32c(5),
            Stored::Bytes => {
                let n = b.load(MemTy::I32, l(f), slot.offset + 4);
                l(b.bin32(BinOp::Add, l(n), i32c(5)))
            }
        };
        b.assign(
            size,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(size), add),
        );
    }
    let buf = b.call_fn(runtime::ALLOC, vec![l(size), i32c(1)], &[ValTy::I32])[0];
    let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(buf)));
    for &i in &part.vars {
        let slot = frame.slots[part.slot(c, i)];
        let (_, ty, _) = part.member(c, i);
        if let Ty::Conserved(_) = ty {
            let v = b.load(MemTy::I64, l(f), slot.offset);
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(v)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            continue;
        }
        if let Ty::Map(kv) = ty {
            encode_map(&mut b, *kv, p, f, slot.offset);
            continue;
        }
        if let Ty::List(item) = ty {
            let rows = b.load(MemTy::I32, l(f), slot.offset);
            let n = b.load(MemTy::I32, l(f), slot.offset + 4);
            let words = too_many
                .iter()
                .find(|(v, _)| *v == i)
                .map(|(_, w)| w.clone());
            encode_rows(&mut b, *item, p, rows, n, words);
            continue;
        }
        if part.in_cells(ty) {
            let mut k = 0;
            encode_cells(&mut b, ty, p, f, slot.offset, &mut k);
            continue;
        }
        match stored(ty) {
            Stored::Cells(_) => unreachable!("cells travel in the cell format"),
            Stored::I64 => {
                let v = b.load(MemTy::I64, l(f), slot.offset);
                let shl = b.bin64(BinOp::Shl, l(v), i64c(1));
                let sign = b.bin64(BinOp::ShrS, l(v), i64c(63));
                let z = b.bin64(BinOp::Xor, l(shl), l(sign));
                let next = b.call_fn(VARINT_WRITE, vec![l(p), l(z)], &[ValTy::I32])[0];
                b.assign(p, patina_ir::Expr::Op(l(next)));
            }
            Stored::F64 => {
                let v = b.load(MemTy::F64, l(f), slot.offset);
                b.store(MemTy::F64, l(p), 0, l(v));
                advance(&mut b, p, i32c(8));
            }
            Stored::I32 if ty == Ty::Bool => {
                let v = b.load(MemTy::I32, l(f), slot.offset);
                b.store(MemTy::U8, l(p), 0, l(v));
                advance(&mut b, p, i32c(1));
            }
            Stored::I32 => {
                let v = b.load(MemTy::I32, l(f), slot.offset);
                let v64 = b.un(UnOp::ExtendU, ValTy::I32, l(v));
                let next = b.call_fn(VARINT_WRITE, vec![l(p), l(v64)], &[ValTy::I32])[0];
                b.assign(p, patina_ir::Expr::Op(l(next)));
            }
            Stored::Bytes => {
                let ptr = b.load(MemTy::I32, l(f), slot.offset);
                let n = b.load(MemTy::I32, l(f), slot.offset + 4);
                let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
                let next = b.call_fn(VARINT_WRITE, vec![l(p), l(n64)], &[ValTy::I32])[0];
                b.assign(p, patina_ir::Expr::Op(l(next)));
                b.emit(Inst::Copy {
                    dst: l(p),
                    src: l(ptr),
                    len: l(n),
                });
                advance(&mut b, p, l(n));
            }
        }
    }
    let len = b.bin32(BinOp::Sub, l(p), l(buf));
    b.ret(vec![l(buf), l(len)]);
    b.finish()
}

/// A list setting of assets kept as their dense ids (criterion 4's C05): each row's
/// first cell the id, and the count marked with [`patina_ir::ASSET_ID_MARK`], until
/// code reads the list ([`asset_setting_fn`] writes each row's two cells).
fn decode_id_list(b: &mut FnBuilder, p: Local, f: Local, offset: u32) {
    use patina_ir::frame::SLOT;
    let stride = 2 * SLOT as i32;
    let n = read_varint32(b, p);
    let bytes = b.bin32(BinOp::Mul, l(n), i32c(stride));
    let rows = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let end = b.bin32(BinOp::Add, l(rows), l(bytes));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(row), l(end));
        b.emit(Inst::BrIf(l(done), 1));
        let id = read_varint32(b, p);
        b.store(MemTy::I32, l(row), 0, l(id));
        b.assign(
            row,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
        );
        b.emit(Inst::Br(0));
    });
    let marked = b.bin32(BinOp::Or, l(n), i32c(patina_ir::ASSET_ID_MARK));
    b.store(MemTy::I32, l(f), offset, l(rows));
    b.store(MemTy::I32, l(f), offset + 4, l(marked));
}
