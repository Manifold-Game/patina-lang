//! Lists' rows and maps' entries, read and written; the sizes of what a
//! value's cells encode to.

use super::*;

/// The memory type of one cell of a flat value.
pub fn cell_mem(t: ValTy) -> MemTy {
    match t {
        ValTy::I32 => MemTy::I32,
        ValTy::I64 => MemTy::I64,
        _ => MemTy::F64,
    }
}

/// An `i64` as a zigzag varint at `p`, advancing it.
pub fn write_zigzag(b: &mut FnBuilder, p: Local, v: Local) {
    let shl = b.bin64(BinOp::Shl, l(v), i64c(1));
    let sign = b.bin64(BinOp::ShrS, l(v), i64c(63));
    let z = b.bin64(BinOp::Xor, l(shl), l(sign));
    let next = b.call_fn(VARINT_WRITE, vec![l(p), l(z)], &[ValTy::I32])[0];
    b.assign(p, patina_ir::Expr::Op(l(next)));
}

/// A list setting's items from the engine's `List`, into rows in this run's
/// memory as a list's are: each item's flat values eight bytes apart
/// ([`patina_ir::lower::list_stride`]). An asset is held as its dense id and
/// turned back into its key through `glue`, as an asset setting's is, its
/// pointer and length in two cells [T3]. The slot holds where the rows are and
/// how many.
pub fn decode_list(
    b: &mut FnBuilder,
    item: Ty,
    glue: Option<String>,
    p: Local,
    f: Local,
    offset: u32,
) {
    if glue.is_none() {
        let (rows, n) = decode_rows_of(b, item, p);
        b.store(MemTy::I32, l(f), offset, l(rows));
        b.store(MemTy::I32, l(f), offset + 4, l(n));
        return;
    }
    let stride = patina_ir::lower::list_stride(item) as i32;
    let n = read_varint32(b, p);
    let bytes = b.bin32(BinOp::Mul, l(n), i32c(stride));
    let rows = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        if let Some(glue) = &glue {
            let id = read_varint32(b, p);
            let key = b.call_fn(glue, vec![l(id)], &[ValTy::I32, ValTy::I32]);
            b.store(MemTy::I32, l(row), 0, l(key[0]));
            b.store(MemTy::I32, l(row), patina_ir::frame::SLOT, l(key[1]));
        }
        b.assign(
            row,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
        );
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
    b.store(MemTy::I32, l(f), offset, l(rows));
    b.store(MemTy::I32, l(f), offset + 4, l(n));
}

/// [`patina_ir::ASSET_SETTING`]`<form>.<host type>(frame, offset)`: the asset setting
/// at `offset` in `frame`, kept as its dense id, made its key through `glue` and left
/// so in the frame (criterion 4's C05). Lowering calls it only while the slot says it
/// is still an id. `form` is `key`, `opt` or `list`, as the decoder kept it. A key
/// `glue` doesn't give (a kind only the server knows, asked outside `server { }`,
/// which no code reads: the checker refuses it) is empty text, or none.
pub fn asset_setting_fn(name: &str, form: &str, glue: &str) -> Function {
    use patina_ir::frame::SLOT;
    let mut b = FnBuilder::new(name, vec![ValTy::I32, ValTy::I32], vec![]);
    let at = b.bin32(BinOp::Add, l(b.param(0)), l(b.param(1)));
    let pair = [ValTy::I32, ValTy::I32];
    match form {
        "key" => {
            let id = b.load(MemTy::I32, l(at), 0);
            let key = b.call_fn(glue, vec![l(id)], &pair);
            b.store(MemTy::I32, l(at), 0, l(key[0]));
            b.store(MemTy::I32, l(at), 4, l(key[1]));
        }
        "opt" => {
            let id = b.load(MemTy::I32, l(at), SLOT);
            let key = b.call_fn(glue, vec![l(id)], &pair);
            let none = b.un(UnOp::Eqz, ValTy::I32, l(key[1]));
            b.if_(l(none), |b| b.store(MemTy::I32, l(at), 0, i32c(0)));
            b.store(MemTy::I32, l(at), SLOT, l(key[0]));
            b.store(MemTy::I32, l(at), 2 * SLOT, l(key[1]));
        }
        _ => {
            let stride = 2 * SLOT as i32;
            let rows = b.load(MemTy::I32, l(at), 0);
            let n = b.load(MemTy::I32, l(at), 4);
            let n = b.bin32(BinOp::And, l(n), i32c(i32::MAX));
            let bytes = b.bin32(BinOp::Mul, l(n), i32c(stride));
            let end = b.bin32(BinOp::Add, l(rows), l(bytes));
            let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeU, l(row), l(end));
                b.emit(Inst::BrIf(l(done), 1));
                let id = b.load(MemTy::I32, l(row), 0);
                let key = b.call_fn(glue, vec![l(id)], &pair);
                b.store(MemTy::I32, l(row), 0, l(key[0]));
                b.store(MemTy::I32, l(row), SLOT, l(key[1]));
                b.assign(
                    row,
                    patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
                );
                b.emit(Inst::Br(0));
            });
            b.store(MemTy::I32, l(at), 4, l(n));
        }
    }
    b.ret(vec![]);
    b.finish()
}

/// A list's rows from the engine's `List`: its count, then each item into a row
/// of its own, as a list keeps its items (eight bytes a flat value, an entity's
/// row as wide as a thing's). An entity that is gone drops out of the list: its
/// row is not kept, and the list is one shorter [T3, dec:682; lang-core-2]. Gives
/// where the rows are and how many.
pub fn decode_rows_of(b: &mut FnBuilder, item: Ty, p: Local) -> (Local, Local) {
    decode_rows_of_as(b, item, p, TraitValues::Bytes)
}

/// [`decode_rows_of`], its items' trait values kept as `traits` says.
pub fn decode_rows_of_as(
    b: &mut FnBuilder,
    item: Ty,
    p: Local,
    traits: TraitValues,
) -> (Local, Local) {
    let stride = patina_ir::lower::list_stride(item) as i32;
    let n = read_varint32(b, p);
    let bytes = b.bin32(BinOp::Mul, l(n), i32c(stride));
    let rows = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    let kept = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut k = 0;
        decode_cells_as(b, item, p, row, 0, &mut k, traits);
        let keep = if item.is_carrier() || matches!(item, Ty::Thing(_)) {
            let handle = b.load(MemTy::I64, l(row), 0);
            b.bin64(BinOp::Ne, l(handle), i64c(patina_ir::lower::task_rt::GONE))
        } else {
            b.set(ValTy::I32, patina_ir::Expr::Op(i32c(1)))
        };
        b.if_(l(keep), |b| {
            b.assign(
                row,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
            );
            b.assign(
                kept,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(kept), i32c(1)),
            );
        });
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
    (rows, kept)
}

/// A list's items written as the engine's `List`: its count, then each item
/// [lang-core-2]. More than the engine keeps (`MAX_LIST_LEN`, 65,536) fails the
/// run, naming the var.
pub fn encode_rows(
    b: &mut FnBuilder,
    item: Ty,
    p: Local,
    rows: Local,
    n: Local,
    too_many: Option<(Operand, Operand)>,
) {
    if let Some((ptr, len)) = too_many {
        let over = b.bin32(BinOp::GtS, l(n), i32c(MOST_ELEMENTS));
        b.if_(l(over), |b| {
            b.call_fn(crate::entries::FAIL_HERE, vec![ptr, len], &[]);
            b.emit(Inst::Trap);
        });
    }
    let stride = patina_ir::lower::list_stride(item) as i32;
    let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
    let next = b.call_fn(VARINT_WRITE, vec![l(p), l(n64)], &[ValTy::I32])[0];
    b.assign(p, patina_ir::Expr::Op(l(next)));
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut k = 0;
        encode_cells(b, item, p, row, 0, &mut k);
        b.assign(
            row,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
        );
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
}

/// Whether a value of type `ty` holds a list or a map: its size is its rows'.
fn holds_rows(ty: Ty) -> bool {
    match ty {
        Ty::List(_) | Ty::Map(_) => true,
        Ty::Opt(t) => holds_rows(*t),
        Ty::Struct(s) => s.fields.iter().any(|(_, t)| holds_rows(*t)),
        _ => false,
    }
}

/// A map's rows, as a record, a list or a map holds one: its count, then each
/// entry's key and value, into rows of their own after a header that says they were
/// not decoded from a part (the map is written whole) [A5; lang-core-2]. An empty
/// map is no rows.
pub fn decode_nested_map(b: &mut FnBuilder, (key, value): (Ty, Ty), p: Local) -> (Local, Local) {
    decode_nested_map_as(b, (key, value), p, TraitValues::Bytes)
}

/// [`decode_nested_map`], its entries' trait values kept as `traits` says.
pub fn decode_nested_map_as(
    b: &mut FnBuilder,
    (key, value): (Ty, Ty),
    p: Local,
    traits: TraitValues,
) -> (Local, Local) {
    use patina_ir::maps::{CAP_AT, HEADER, INDEX_AT, LOW_AT, READ_AT, TABLE_AT};
    let stride = patina_ir::lower::map_stride(key, value) as i32;
    let n = read_varint32(b, p);
    let rows = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    let some = b.bin32(BinOp::Ne, l(n), i32c(0));
    b.if_(l(some), |b| {
        let bytes = b.bin32(BinOp::Mul, l(n), i32c(stride));
        let size = b.bin32(BinOp::Add, l(bytes), i32c(HEADER));
        let base = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
        b.store(MemTy::I32, l(base), CAP_AT, l(n));
        b.store(MemTy::I32, l(base), READ_AT, i32c(0));
        b.store(MemTy::I32, l(base), LOW_AT, i32c(0));
        b.store(MemTy::I32, l(base), TABLE_AT, i32c(0));
        b.store(MemTy::I64, l(base), INDEX_AT, i64c(0));
        let first = b.bin32(BinOp::Add, l(base), i32c(HEADER));
        b.assign(rows, patina_ir::Expr::Op(l(first)));
        let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(first)));
        let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            if matches!(key, Ty::Enum(_)) {
                b.store(MemTy::I64, l(row), 0, i64c(0));
            }
            let mut k = 0;
            decode_cells_as(b, key, p, row, 0, &mut k, traits);
            decode_cells_as(b, value, p, row, 0, &mut k, traits);
            // An entry whose entity key or thing value is gone drops out [A5;
            // lang-core-4].
            let drops = gone_cells((key, value));
            if !drops.is_empty() {
                let gone = row_gone(b, row, &drops);
                b.if_(l(gone), |b| {
                    b.assign(
                        row,
                        patina_ir::Expr::Bin(BinOp::Sub, ValTy::I32, l(row), i32c(stride)),
                    );
                    b.assign(
                        n,
                        patina_ir::Expr::Bin(BinOp::Sub, ValTy::I32, l(n), i32c(1)),
                    );
                    b.assign(
                        i,
                        patina_ir::Expr::Bin(BinOp::Sub, ValTy::I32, l(i), i32c(1)),
                    );
                });
            }
            b.assign(
                row,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
            );
            b.assign(
                i,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
            );
            b.emit(Inst::Br(0));
        });
    });
    (rows, n)
}

/// [`decode_nested_map`]'s other half: the count, then each entry.
pub fn encode_nested_map(
    b: &mut FnBuilder,
    (key, value): (Ty, Ty),
    p: Local,
    rows: Local,
    n: Local,
) {
    let stride = patina_ir::lower::map_stride(key, value) as i32;
    let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
    let next = b.call_fn(VARINT_WRITE, vec![l(p), l(n64)], &[ValTy::I32])[0];
    b.assign(p, patina_ir::Expr::Op(l(next)));
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut k = 0;
        encode_cells(b, key, p, row, 0, &mut k);
        encode_cells(b, value, p, row, 0, &mut k);
        b.assign(
            row,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
        );
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
}

/// The most bytes a map's `n` rows take as the engine's list: five for the count,
/// then each entry's key and value ([`cells_size`]) [lang-core-2].
pub fn map_rows_size(b: &mut FnBuilder, (key, value): (Ty, Ty), rows: Local, n: Local) -> Local {
    let size = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(5)));
    let stride = patina_ir::lower::map_stride(key, value) as i32;
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut k = 0;
        let a = cells_size(b, key, row, 0, &mut k);
        let c = cells_size(b, value, row, 0, &mut k);
        let both = b.bin32(BinOp::Add, l(a), l(c));
        b.assign(
            size,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(both)),
        );
        b.assign(
            row,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
        );
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
    size
}

/// The most elements a kept list or map holds: the engine's `MAX_LIST_LEN`.
pub const MOST_ELEMENTS: i32 = 65_536;

/// The most bytes `n` rows of `item`s take as the engine's `List`: five for the
/// count, then each item's ([`cells_size`]) [lang-core-2].
pub fn rows_size(b: &mut FnBuilder, item: Ty, rows: Local, n: Local) -> Local {
    let size = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(5)));
    let stride = patina_ir::lower::list_stride(item) as i32;
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut k = 0;
        let one = cells_size(b, item, row, 0, &mut k);
        b.assign(
            size,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(one)),
        );
        b.assign(
            row,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
        );
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
    size
}

/// The most bytes the value of type `ty` in the cells of `f` from cell `*k` of the
/// slot at `offset` takes in [`encode_cells`]' format, advancing `k`: eleven a cell,
/// a string's bytes and five, a list's items [lang-core-2].
pub fn cells_size(b: &mut FnBuilder, ty: Ty, f: Local, offset: u32, k: &mut u32) -> Local {
    use patina_ir::frame::SLOT;
    let at = |k: u32| offset + SLOT * k;
    match ty {
        t if patina_ir::frame::text_like(t) => {
            let len = b.load(MemTy::I32, l(f), at(*k + 1));
            *k += 2;
            b.bin32(BinOp::Add, l(len), i32c(5))
        }
        Ty::List(item) => {
            let rows = b.load(MemTy::I32, l(f), at(*k));
            let n = b.load(MemTy::I32, l(f), at(*k + 1));
            *k += 2;
            rows_size(b, *item, rows, n)
        }
        Ty::Map(kv) => {
            let rows = b.load(MemTy::I32, l(f), at(*k));
            let n = b.load(MemTy::I32, l(f), at(*k + 1));
            *k += 2;
            map_rows_size(b, *kv, rows, n)
        }
        Ty::Struct(s) => {
            let size = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
            for (_, t) in &s.fields {
                let one = cells_size(b, *t, f, offset, k);
                b.assign(
                    size,
                    patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(one)),
                );
            }
            size
        }
        Ty::Opt(t) if !t.has_niche() && !t.is_carrier() => {
            *k += 1;
            let inner = cells_size(b, *t, f, offset, k);
            b.bin32(BinOp::Add, l(inner), i32c(1))
        }
        // A data file's time, as its text: at most [`super::data_time::MOST`].
        Ty::Time if super::data_time::on() => {
            *k += 1;
            b.set(
                ValTy::I32,
                patina_ir::Expr::Op(i32c(super::data_time::MOST)),
            )
        }
        other => {
            let cells = patina_ir::lower::flat(other).len() as u32;
            *k += cells;
            b.set(ValTy::I32, patina_ir::Expr::Op(i32c(11 * cells as i32 + 2)))
        }
    }
}

/// A map's rows from the engine's `List` of `{ key, value }` records, in the order
/// they were added, into fixed-stride rows in this run's memory: the key, then the
/// value's cells, as [`patina_ir::maps`] reads them [A5]. The var's slot holds
/// where they are and how many.
pub fn decode_map(b: &mut FnBuilder, (key, value): (Ty, Ty), p: Local, f: Local, offset: u32) {
    let stride = patina_ir::lower::map_stride(key, value) as i32;
    let n = read_varint32(b, p);
    // An empty map is no rows, as a map nothing was ever put in: nothing to make,
    // and nothing to write back but its count (rows and count, eight bytes, in one
    // store).
    let none = b.un(UnOp::Eqz, ValTy::I32, l(n));
    b.if_else(
        l(none),
        |b| b.store(MemTy::I64, l(f), offset, patina_ir::build::i64c(0)),
        |b| decode_rows(b, stride, (key, value), n, p, f, offset),
    );
}

/// Where in a map's row an entity is that drops the entry out when it is gone: an
/// entity key's cell, and a thing value's first cell [A5; lang-core-4]. None for any
/// other map: its rows are read as they are.
pub fn gone_cells((key, value): (Ty, Ty)) -> Vec<u32> {
    let mut at = Vec::new();
    if key.is_carrier() {
        at.push(0);
    }
    if matches!(value, Ty::Thing(_)) {
        at.push(patina_ir::lower::key_width(key));
    }
    at
}

/// Whether the row at `row` names an entity that is gone, at any of `at`.
pub fn row_gone(b: &mut FnBuilder, row: Local, at: &[u32]) -> Local {
    let gone = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    for off in at {
        let handle = b.load(MemTy::I64, l(row), *off);
        let is = b.bin64(BinOp::Eq, l(handle), i64c(patina_ir::lower::task_rt::GONE));
        b.assign(
            gone,
            patina_ir::Expr::Bin(BinOp::Or, ValTy::I32, l(gone), l(is)),
        );
    }
    gone
}

/// [`decode_map`]'s `n` rows, `n` more than none.
fn decode_rows(
    b: &mut FnBuilder,
    stride: i32,
    (key, value): (Ty, Ty),
    n: Local,
    p: Local,
    f: Local,
    offset: u32,
) {
    use patina_ir::maps::{CAP_AT, HEADER, INDEX_AT, LOW_AT, READ_AT, TABLE_AT};
    // The rows, after their header: room for as many as there are, no loop reading
    // them, none changed, and where each row's bytes are, so that writing the map
    // back copies the rows a run did not change ([`patina_ir::maps`]).
    let bytes = b.bin32(BinOp::Mul, l(n), i32c(stride));
    let size = b.bin32(BinOp::Add, l(bytes), i32c(HEADER));
    let base = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    let ends = b.bin32(BinOp::Add, l(n), i32c(1));
    let ends = b.bin32(BinOp::Mul, l(ends), i32c(4));
    let table = b.call_fn(runtime::ALLOC, vec![l(ends), i32c(4)], &[ValTy::I32])[0];
    b.store(MemTy::I32, l(base), CAP_AT, l(n));
    b.store(MemTy::I32, l(base), READ_AT, i32c(0));
    b.store(MemTy::I32, l(base), LOW_AT, l(n));
    b.store(MemTy::I32, l(base), TABLE_AT, l(table));
    // No index yet, and no lookup has looked at a row ([`patina_ir::maps`]): the two
    // fields, eight bytes, in one store.
    b.store(MemTy::I64, l(base), INDEX_AT, patina_ir::build::i64c(0));
    let rows = b.bin32(BinOp::Add, l(base), i32c(HEADER));
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    let mark = b.set(ValTy::I32, patina_ir::Expr::Op(l(table)));
    // An entry whose entity key or thing value is gone drops out [A5; lang-core-4]:
    // the rows from the first one dropped are written back anew.
    let drops = gone_cells((key, value));
    let kept = (!drops.is_empty()).then(|| b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0))));
    b.loop_(|b| {
        b.store(MemTy::I32, l(mark), 0, l(p));
        b.assign(
            mark,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(mark), i32c(4)),
        );
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut k = 0;
        // An enum's case is a whole int in a key's row: its other bytes are 0
        // [lang-core-2].
        if matches!(key, Ty::Enum(_)) {
            b.store(MemTy::I64, l(row), 0, patina_ir::build::i64c(0));
        }
        decode_cells(b, key, p, row, 0, &mut k);
        decode_cells(b, value, p, row, 0, &mut k);
        match kept {
            Some(kept) => {
                let gone = row_gone(b, row, &drops);
                b.if_else(
                    l(gone),
                    |b| {
                        let low = b.load(MemTy::I32, l(base), LOW_AT);
                        let below = b.bin32(BinOp::LtS, l(kept), l(low));
                        b.if_(l(below), |b| b.store(MemTy::I32, l(base), LOW_AT, l(kept)));
                    },
                    |b| {
                        b.assign(
                            row,
                            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
                        );
                        b.assign(
                            kept,
                            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(kept), i32c(1)),
                        );
                    },
                );
            }
            None => b.assign(
                row,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
            ),
        }
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
    b.store(MemTy::I32, l(f), offset, l(rows));
    b.store(MemTy::I32, l(f), offset + 4, l(kept.unwrap_or(n)));
}

/// The most bytes a map's rows take as the engine's list: ten an int key, eleven
/// a cell, and the bytes of a string key and of a stack's kind.
pub fn map_size(b: &mut FnBuilder, (key, value): (Ty, Ty), f: Local, offset: u32) -> Local {
    // A value that holds a list or a map: each row's own size [lang-core-2].
    if holds_rows(value) {
        let rows = b.load(MemTy::I32, l(f), offset);
        let n = b.load(MemTy::I32, l(f), offset + 4);
        return map_rows_size(b, (key, value), rows, n);
    }
    let n = b.load(MemTy::I32, l(f), offset + 4);
    let flat = patina_ir::lower::flat;
    let key_bytes = match key {
        Ty::Int => 10,
        other => 11 * flat(other).len() as i32,
    };
    let cells = flat(value).len() as i32;
    let per = b.bin32(BinOp::Mul, l(n), i32c(key_bytes + 11 * cells));
    let size = b.bin32(BinOp::Add, l(per), i32c(5));
    let kw = patina_ir::lower::key_width(key);
    // Text in the row: a string key's length, a stack's kind's, and each string's
    // in the value.
    let lens: Vec<u32> = (key == Ty::Str)
        .then_some(8)
        .into_iter()
        .chain(stack_kind(value).map(|at| kw + 8 * (at as u32 + 2)))
        .chain(
            strings_in(value)
                .into_iter()
                .map(|at| kw + 8 * (at as u32 + 1)),
        )
        .collect();
    if !lens.is_empty() {
        let stride = patina_ir::lower::map_stride(key, value) as i32;
        let rows = b.load(MemTy::I32, l(f), offset);
        let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
        let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            for at in &lens {
                let len = b.load(MemTy::I32, l(row), *at);
                b.assign(
                    size,
                    patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(len)),
                );
            }
            b.assign(
                row,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
            );
            b.assign(
                i,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
            );
            b.emit(Inst::Br(0));
        });
    }
    size
}

/// Where each string is among a value's flat values: a string itself, or a struct's
/// string fields [rung 13, after stage 6].
fn strings_in(ty: Ty) -> Vec<usize> {
    match ty {
        Ty::Str => vec![0],
        Ty::Struct(s) => {
            let mut at = 0;
            let mut out = Vec::new();
            for (_, t) in &s.fields {
                if *t == Ty::Str {
                    out.push(at);
                }
                at += patina_ir::lower::flat(*t).len();
            }
            out
        }
        _ => Vec::new(),
    }
}

/// Where a stack is among a value's flat values, when the value holds one.
fn stack_kind(ty: Ty) -> Option<usize> {
    match ty {
        t @ Ty::Host(_) if t.is_counted_kind() => Some(0),
        Ty::Struct(s) => {
            let mut at = 0;
            for (_, t) in &s.fields {
                if let Some(o) = stack_kind(*t) {
                    return Some(at + o);
                }
                at += patina_ir::lower::flat(*t).len();
            }
            None
        }
        _ => None,
    }
}

/// A map's rows as the engine's `List` of `{ key, value }` records [A5].
pub fn encode_map(b: &mut FnBuilder, (key, value): (Ty, Ty), p: Local, f: Local, offset: u32) {
    use patina_ir::maps::{HEADER, LOW_AT, TABLE_AT};
    let stride = patina_ir::lower::map_stride(key, value) as i32;
    let rows = b.load(MemTy::I32, l(f), offset);
    let n = b.load(MemTy::I32, l(f), offset + 4);
    let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
    let next = b.call_fn(VARINT_WRITE, vec![l(p), l(n64)], &[ValTy::I32])[0];
    b.assign(p, patina_ir::Expr::Op(l(next)));
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    // The rows before the first one the run changed are the bytes they were decoded
    // from ([`patina_ir::maps`]).
    let some = b.bin32(BinOp::Ne, l(rows), i32c(0));
    b.if_(l(some), |b| {
        let header = b.bin32(BinOp::Sub, l(rows), i32c(HEADER));
        let table = b.load(MemTy::I32, l(header), TABLE_AT);
        let low = b.load(MemTy::I32, l(header), LOW_AT);
        let decoded = b.bin32(BinOp::Ne, l(table), i32c(0));
        let kept = b.bin32(BinOp::Ne, l(low), i32c(0));
        let both = b.bin32(BinOp::And, l(decoded), l(kept));
        b.if_(l(both), |b| {
            let from = b.load(MemTy::I32, l(table), 0);
            let last = b.bin32(BinOp::Mul, l(low), i32c(4));
            let last = b.bin32(BinOp::Add, l(table), l(last));
            let to = b.load(MemTy::I32, l(last), 0);
            let len = b.bin32(BinOp::Sub, l(to), l(from));
            b.emit(Inst::Copy {
                dst: l(p),
                src: l(from),
                len: l(len),
            });
            b.assign(
                p,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(len)),
            );
            b.assign(i, patina_ir::Expr::Op(l(low)));
            let skipped = b.bin32(BinOp::Mul, l(low), i32c(stride));
            b.assign(
                row,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), l(skipped)),
            );
        });
    });
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut k = 0;
        encode_cells(b, key, p, row, 0, &mut k);
        encode_cells(b, value, p, row, 0, &mut k);
        b.assign(
            row,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
        );
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
}
