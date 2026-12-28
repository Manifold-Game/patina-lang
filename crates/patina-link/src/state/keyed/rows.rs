//! Lists and maps kept by their parts' names: a list whose items are a struct, an
//! enum or an optional one, and a map whose keys or values are, written item by item
//! as [`super`] writes one value, so another build reads each item field by field
//! and case by case.
//!
//! A list is its count (a varint), then each item. A map is its count, then each
//! entry's key and value, each by its parts' names when it is kept so and in the cell
//! format when not (an int key, a string value). An item or an entry the reader can't
//! carry drops out ([`super::decode`]'s `lost`), as an entity that is gone does: so
//! does an entry whose key is an entity that is gone, or whose enum key another
//! entry already holds (two of the old build's cases renamed into one).
//!
//! A list's rows and a map's are laid out as the language keeps them: each item's
//! flat values eight bytes apart ([`patina_ir::lower::list_stride`]), and a map's
//! rows after a header ([`patina_ir::maps`]) that says they were not decoded from a
//! part, so the map is written whole.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Inst, Local, MemTy, UnOp, ValTy, runtime};
use patina_sema::{HostPrelude, Ty};

use super::{add, decode_from, encode_part, part_size};
use crate::codec::{VARINT_WRITE, gone_cells, read_varint32, row_gone};

/// The bytes of a varint count, at most: a `u32`'s five.
const COUNT: i32 = 5;

/// A list's or a map's slot as a frame keeps a var's (where its rows are, and how
/// many, in one eight-byte slot), or as a struct's cells keep a field's (two cells).
#[derive(Clone, Copy)]
enum Slot {
    /// A var's slot at this byte of the frame.
    Var(u32),
    /// Two cells, from this byte.
    Cells(u32),
}

impl Slot {
    /// Where the count is kept, from the rows' place.
    fn count_at(self) -> u32 {
        match self {
            Slot::Var(at) => at + 4,
            Slot::Cells(at) => at + patina_ir::frame::SLOT,
        }
    }

    fn rows_at(self) -> u32 {
        match self {
            Slot::Var(at) | Slot::Cells(at) => at,
        }
    }

    /// The rows and their count, read from frame `f`.
    fn load(self, b: &mut FnBuilder, f: Local) -> (Local, Local) {
        let rows = b.load(MemTy::I32, l(f), self.rows_at());
        let n = b.load(MemTy::I32, l(f), self.count_at());
        (rows, n)
    }

    fn store(self, b: &mut FnBuilder, f: Local, (rows, n): (Local, Local)) {
        b.store(MemTy::I32, l(f), self.rows_at(), l(rows));
        b.store(MemTy::I32, l(f), self.count_at(), l(n));
    }
}

/// The value of keyed type `ty` held by a var at byte `offset` of frame `f`, written
/// at `p`: a list or a map from the var's slot, anything else from its cells.
pub fn encode_var(
    b: &mut FnBuilder,
    ty: Ty,
    prelude: &HostPrelude,
    (p, f): (Local, Local),
    offset: u32,
) {
    match ty {
        Ty::List(_) | Ty::Map(_) => encode_slot(b, ty, prelude, p, (f, Slot::Var(offset))),
        t => super::encode(b, t, prelude, (p, f), offset, &mut 0),
    }
}

/// The most bytes [`encode_var`] writes for the var.
pub fn size_var(b: &mut FnBuilder, ty: Ty, prelude: &HostPrelude, f: Local, offset: u32) -> Local {
    match ty {
        Ty::List(_) | Ty::Map(_) => size_slot(b, ty, prelude, (f, Slot::Var(offset))),
        t => super::size(b, t, prelude, f, offset, &mut 0),
    }
}

/// A value saved as `from`, read at `p` into the var of type `ty` at byte `offset` of
/// frame `f`: the var's own type, of a keyed one, or a list or a map it is widened from
/// ([`crate::carry::Carry::Inside`]).
pub fn decode_var(
    b: &mut FnBuilder,
    (from, ty): (Ty, Ty),
    prelude: &HostPrelude,
    (p, f): (Local, Local),
    offset: u32,
) {
    match ty {
        Ty::List(_) | Ty::Map(_) => {
            let got = decode_rows(b, (from, ty), prelude, p);
            Slot::Var(offset).store(b, f, got);
        }
        t => super::decode(b, t, prelude, (p, f), (offset, &mut 0), None),
    }
}

/// [`super::encode`] of a list or a map whose two cells start at byte `at` of `f`,
/// advancing `k` past them.
pub(super) fn encode_cells(
    b: &mut FnBuilder,
    ty: Ty,
    prelude: &HostPrelude,
    (p, f): (Local, Local),
    at: u32,
    k: &mut u32,
) {
    encode_slot(b, ty, prelude, p, (f, Slot::Cells(at)));
    *k += 2;
}

/// [`super::size`] of a list or a map whose two cells start at byte `at` of `f`.
pub(super) fn size_cells(
    b: &mut FnBuilder,
    ty: Ty,
    prelude: &HostPrelude,
    (f, at): (Local, u32),
    k: &mut u32,
) -> Local {
    *k += 2;
    size_slot(b, ty, prelude, (f, Slot::Cells(at)))
}

/// [`super::decode`] of a list or a map, saved as `from`, into the two cells from byte
/// `at` of `f`.
pub(super) fn decode_cells(
    b: &mut FnBuilder,
    (from, ty): (Ty, Ty),
    prelude: &HostPrelude,
    (p, f): (Local, Local),
    at: u32,
    k: &mut u32,
) {
    let got = decode_rows(b, (from, ty), prelude, p);
    Slot::Cells(at).store(b, f, got);
    *k += 2;
}

/// The parts of a row of a list of `ty`s or a map of `ty`'s entries, in order, and
/// the bytes from one row to the next.
fn row_of(ty: Ty) -> (Vec<Ty>, i32) {
    match ty {
        Ty::List(item) => (vec![*item], patina_ir::lower::list_stride(*item) as i32),
        Ty::Map(kv) => (
            vec![kv.0, kv.1],
            patina_ir::lower::map_stride(kv.0, kv.1) as i32,
        ),
        other => unreachable!("`{other}` has no rows"),
    }
}

/// A loop over the `n` rows from `rows`, `stride` bytes apart, `body` written once
/// for the row at hand.
fn each_row(
    b: &mut FnBuilder,
    (rows, n, stride): (Local, Local, i32),
    body: impl FnOnce(&mut FnBuilder, Local),
) {
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        body(b, row);
        add(b, row, i32c(stride));
        add(b, i, i32c(1));
        b.emit(Inst::Br(0));
    });
}

/// A list's or a map's count, then each row's parts.
fn encode_slot(
    b: &mut FnBuilder,
    ty: Ty,
    prelude: &HostPrelude,
    p: Local,
    (f, slot): (Local, Slot),
) {
    let (parts, stride) = row_of(ty);
    let (rows, n) = slot.load(b, f);
    let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
    let next = b.call_fn(VARINT_WRITE, vec![l(p), l(n64)], &[ValTy::I32])[0];
    b.assign(p, patina_ir::Expr::Op(l(next)));
    each_row(b, (rows, n, stride), |b, row| {
        let mut k = 0;
        for t in &parts {
            encode_part(b, *t, prelude, (p, row), 0, &mut k);
        }
    });
}

/// The most bytes [`encode_slot`] writes.
fn size_slot(b: &mut FnBuilder, ty: Ty, prelude: &HostPrelude, (f, slot): (Local, Slot)) -> Local {
    let (parts, stride) = row_of(ty);
    let (rows, n) = slot.load(b, f);
    let total = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(COUNT)));
    each_row(b, (rows, n, stride), |b, row| {
        let mut k = 0;
        for t in &parts {
            let one = part_size(b, *t, prelude, row, 0, &mut k);
            add(b, total, l(one));
        }
    });
    total
}

/// A list's or a map's rows, saved as `from`'s, read at `p` as `ty`'s, in the call's
/// heap: where they are, and how many were kept. A map's rows follow a fresh header; an empty map is no rows.
fn decode_rows(
    b: &mut FnBuilder,
    (from, ty): (Ty, Ty),
    prelude: &HostPrelude,
    p: Local,
) -> (Local, Local) {
    use patina_ir::maps::{CAP_AT, HEADER, INDEX_AT, LOW_AT, READ_AT, TABLE_AT};
    let (saved, _) = row_of(from);
    let (parts, stride) = row_of(ty);
    let map = matches!(ty, Ty::Map(_));
    let n = read_varint32(b, p);
    let bytes = b.bin32(BinOp::Mul, l(n), i32c(stride));
    let head = if map { HEADER } else { 0 };
    let size = b.bin32(BinOp::Add, l(bytes), i32c(head));
    let base = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    if map {
        b.store(MemTy::I32, l(base), CAP_AT, l(n));
        b.store(MemTy::I32, l(base), READ_AT, i32c(0));
        b.store(MemTy::I32, l(base), LOW_AT, i32c(0));
        b.store(MemTy::I32, l(base), TABLE_AT, i32c(0));
        b.store(MemTy::I64, l(base), INDEX_AT, i64c(0));
    }
    let rows = b.bin32(BinOp::Add, l(base), i32c(head));
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let kept = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let lost = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
        // An enum's case is a whole int in a key's row: its other bytes are 0
        // [lang-core-2].
        if map && matches!(parts[0], Ty::Enum(_)) {
            b.store(MemTy::I64, l(row), 0, i64c(0));
        }
        let mut k = 0;
        for (s, t) in saved.iter().zip(&parts) {
            decode_from(b, (*s, *t), prelude, (p, row), (0, &mut k), Some(lost));
        }
        if map {
            drop_unkeyable(b, (parts[0], parts[1]), (rows, row, stride), lost);
        }
        let keep = b.un(UnOp::Eqz, ValTy::I32, l(lost));
        b.if_(l(keep), |b| {
            add(b, row, i32c(stride));
            add(b, kept, i32c(1));
        });
        add(b, i, i32c(1));
        b.emit(Inst::Br(0));
    });
    // A map that keeps no entry is no rows, as one nothing was ever put in.
    let rows = if map {
        let none = b.un(UnOp::Eqz, ValTy::I32, l(kept));
        let out = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
        b.if_(l(none), |b| b.assign(out, patina_ir::Expr::Op(i32c(0))));
        out
    } else {
        rows
    };
    (rows, kept)
}

/// A map's entry at `row`, after the kept rows from `rows`, lost when its entity key
/// or thing value is gone [A5; lang-core-4], or when its enum key is one an entry
/// kept already holds: two of the old build's cases renamed into one keep the first.
fn drop_unkeyable(
    b: &mut FnBuilder,
    (key, value): (Ty, Ty),
    (rows, row, stride): (Local, Local, i32),
    lost: Local,
) {
    let drops = gone_cells((key, value));
    if !drops.is_empty() {
        let gone = row_gone(b, row, &drops);
        b.assign(
            lost,
            patina_ir::Expr::Bin(BinOp::Or, ValTy::I32, l(lost), l(gone)),
        );
    }
    if matches!(key, Ty::Enum(_)) {
        let case = b.load(MemTy::I32, l(row), 0);
        let earlier = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeU, l(earlier), l(row));
            b.emit(Inst::BrIf(l(done), 1));
            let held = b.load(MemTy::I32, l(earlier), 0);
            let same = b.bin32(BinOp::Eq, l(held), l(case));
            b.assign(
                lost,
                patina_ir::Expr::Bin(BinOp::Or, ValTy::I32, l(lost), l(same)),
            );
            add(b, earlier, i32c(stride));
            b.emit(Inst::Br(0));
        });
    }
}
