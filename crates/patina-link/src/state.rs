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
//! The format is eight bytes that name it ([`MAGIC`]), then a **record** for each
//! var: the key of its name (`u64`, [`carry::key`]), the length of the rest (`u32`),
//! the key of its saved type (`u64`, [`carry::saved_type`]), and its value, the
//! postcard of the cell codecs ([`crate::codec`]), or, for a struct or an enum and a
//! list or a map that holds one, its parts by name ([`keyed`]). Another build of the unit reads each of its vars from
//! the record of its name, or of an old name (`was`), and keeps, widens or starts it
//! again as [`crate::carry`] says, a struct field by field and an enum by its case's
//! name; bytes of another format read as none, and every var starts again. Settings
//! aren't kept: code can't change them, so a fresh frame has them.

pub mod keyed;

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::{FrameLayout, SLOT, Stored, stored};
use patina_ir::{BinOp, Function, Inst, Local, MemTy, UnOp, ValTy, runtime};
use patina_sema::{HostPrelude, Ty, UnitSig};

use crate::carry::{self, Carry};
use crate::codec::{
    VARINT_WRITE, advance, cells_size, decode_cells, decode_list, decode_map, encode_cells,
    encode_map, encode_rows, map_size, read_varint, read_varint32, rows_size,
};

/// The eight bytes a unit's state starts with: this format's name
/// (`patina-state 4`, FNV-1a).
pub const MAGIC: u64 = 0xc7d5_bd91_4e17_0028;

/// `patina.state.find(at, end, key) -> (bytes, len)`: the record of `key` among the
/// records from `at` to `end` (each a `u64` key, a `u32` length and that many
/// bytes): where its bytes are and their length, or `(0, 0)` when none has it or the
/// records say more than they hold.
pub const FIND: &str = "patina.state.find";

/// A record's bytes before its own: its key and its length.
pub const RECORD_HEAD: i32 = 12;

/// The name of the record a copy's bytes keep the version they were kept at under,
/// on a host that releases builds over the copies it keeps
/// ([`crate::generic::releases::Releasing::Copies`]): a name no var can have. Its
/// bytes are the key of [`VERSION_TYPE`], then the version as an `i64`.
pub const VERSION_RECORD: &str = "--version";

/// The saved type of the version record ([`VERSION_RECORD`]).
pub const VERSION_TYPE: &str = "version";

/// Whether a var of type `ty` can be kept as bytes, or why not, on a host that
/// keeps a ledger or not (`ledger`): with one, an amount is in its cell and only its
/// place is in the bytes, and a unique struct's plain fields are kept as a struct's.
///
/// The rule is the checker's ([`patina_sema::limits::kept_between_runs`]), which
/// refuses such a var where it is declared on a host whose backend keeps state so.
pub fn keepable(ty: Ty, ledger: bool) -> Result<(), String> {
    if patina_sema::limits::kept_between_runs(ty, ledger) {
        Ok(())
    } else {
        Err(format!(
            "a var of type `{ty}` can't be kept between runs by this backend: it keeps              numbers, quantities, bools, strings, enums, structs, entities, optionals,              lists and maps of these, and host handles and vectors{}",
            if ledger {
                ", and amounts and unique values as a var's own value or a map's value"
            } else {
                ""
            }
        ))
    }
}

/// That every var of `units` can be kept, on a host that keeps a ledger or not, or
/// the first that can't, named.
pub fn check(units: &[UnitSig], ledger: bool) -> Result<(), String> {
    for u in units {
        for v in &u.vars {
            keepable(v.ty, ledger).map_err(|e| format!("`{}.{}`: {e}", u.name, v.name))?;
        }
    }
    Ok(())
}

/// A host vector the cell codecs don't know by name, kept here slot by slot when a
/// var holds it: its slots, every one a float or a whole number.
fn top_flat(ty: Ty) -> Option<Vec<ValTy>> {
    let Ty::Host(h) = ty else { return None };
    let layout = h.repr.layout()?;
    if layout.unique || patina_sema::limits::kept_anywhere(ty) {
        return None;
    }
    let slots = patina_ir::lower::flat(ty);
    slots
        .iter()
        .all(|t| matches!(t, ValTy::F64 | ValTy::I64))
        .then_some(slots)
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
/// `layout`, in the call's heap; its types read in `prelude`. With a `version`, the
/// bytes end with the record of the version they are kept at ([`VERSION_RECORD`]).
pub fn encoder(
    name: &str,
    unit: &UnitSig,
    layout: &FrameLayout,
    prelude: &HostPrelude,
    version: Option<u16>,
) -> Function {
    let mut b = FnBuilder::new(name, vec![ValTy::I32], vec![ValTy::I32, ValTy::I32]);
    let f = b.param(0);
    // The most the vars take: ten bytes an int, eight a float, five an enum case,
    // one a bool, five and the bytes a string; a list's and a map's rows; and each
    // record's head and type.
    let base = 8 + version.map_or(0, |_| RECORD_HEAD + 16);
    let size = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(base)));
    for (i, v) in unit.vars.iter().enumerate() {
        let offset = layout.var(i).offset;
        if keyed::keyed(v.ty) {
            let add = keyed::size_var(&mut b, v.ty, prelude, f, offset);
            let add = b.bin32(BinOp::Add, l(add), i32c(RECORD_HEAD + 8));
            b.assign(
                size,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(add)),
            );
            continue;
        }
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
        let add = b.bin32(BinOp::Add, add, i32c(RECORD_HEAD + 8));
        b.assign(
            size,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(add)),
        );
    }
    let buf = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(buf)));
    b.store(MemTy::I64, l(p), 0, i64c(MAGIC as i64));
    advance(&mut b, p, i32c(8));
    for (i, v) in unit.vars.iter().enumerate() {
        b.store(MemTy::I64, l(p), 0, i64c(carry::key(&v.name) as i64));
        let head = b.set(ValTy::I32, patina_ir::Expr::Op(l(p)));
        let ty = carry::saved_type(v.ty, prelude);
        b.store(
            MemTy::I64,
            l(p),
            RECORD_HEAD as u32,
            i64c(carry::key(&ty) as i64),
        );
        advance(&mut b, p, i32c(RECORD_HEAD + 8));
        if keyed::keyed(v.ty) {
            keyed::encode_var(&mut b, v.ty, prelude, (p, f), layout.var(i).offset);
        } else {
            encode_var(&mut b, v.ty, p, f, layout.var(i).offset);
        }
        // The record's length: from after its head to here.
        let from = b.bin32(BinOp::Add, l(head), i32c(RECORD_HEAD));
        let len = b.bin32(BinOp::Sub, l(p), l(from));
        b.store(MemTy::I32, l(head), 8, l(len));
    }
    if let Some(v) = version {
        b.store(MemTy::I64, l(p), 0, i64c(carry::key(VERSION_RECORD) as i64));
        b.store(MemTy::I32, l(p), 8, i32c(16));
        let body = RECORD_HEAD as u32;
        b.store(
            MemTy::I64,
            l(p),
            body,
            i64c(carry::key(VERSION_TYPE) as i64),
        );
        b.store(MemTy::I64, l(p), body + 8, i64c(i64::from(v)));
        advance(&mut b, p, i32c(RECORD_HEAD + 16));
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
/// `layout`, into the frame, each var from the record of its name or an old name,
/// carried as [`crate::carry`] says; a var no record holds keeps its starting value.
/// 0, the frame untouched, when the bytes are of no state this format writes (or
/// none). A text's bytes are left where they are, so the bytes must outlive the run.
pub fn decoder(
    name: &str,
    unit: &UnitSig,
    layout: &FrameLayout,
    prelude: &HostPrelude,
) -> Function {
    let mut b = FnBuilder::new(
        name,
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let (p, n, f) = (b.param(0), b.param(1), b.param(2));
    let short = b.bin32(BinOp::LtU, l(n), i32c(8));
    b.if_(l(short), |b| b.ret(vec![i32c(0)]));
    let magic = b.load(MemTy::I64, l(p), 0);
    let other = b.bin64(BinOp::Ne, l(magic), i64c(MAGIC as i64));
    b.if_(l(other), |b| b.ret(vec![i32c(0)]));
    let start = b.bin32(BinOp::Add, l(p), i32c(8));
    let end = b.bin32(BinOp::Add, l(p), l(n));
    for (i, v) in unit.vars.iter().enumerate() {
        let offset = layout.var(i).offset;
        let at = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
        let len = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
        for name in std::iter::once(&v.name).chain(&v.was) {
            let none = b.bin32(BinOp::Eq, l(at), i32c(0));
            b.if_(l(none), |b| {
                let key = i64c(carry::key(name) as i64);
                let r = b.call_fn(FIND, vec![l(start), l(end), key], &[ValTy::I32; 2]);
                b.assign(at, patina_ir::Expr::Op(l(r[0])));
                b.assign(len, patina_ir::Expr::Op(l(r[1])));
            });
        }
        let typed = b.bin32(BinOp::GeU, l(len), i32c(8));
        let found = b.bin32(BinOp::Ne, l(at), i32c(0));
        let found = b.bin32(BinOp::And, l(found), l(typed));
        b.if_(l(found), |b| {
            let saved = b.load(MemTy::I64, l(at), 0);
            let q = b.bin32(BinOp::Add, l(at), i32c(8));
            let rest = b.bin32(BinOp::Sub, l(len), i32c(8));
            for (ty, how) in carry::sources(v.ty, prelude) {
                let is = b.bin64(BinOp::Eq, l(saved), i64c(carry::key(&ty) as i64));
                b.if_(l(is), |b| {
                    carry_var(b, (v.ty, how), prelude, [q, rest], f, offset)
                });
            }
        });
    }
    b.ret(vec![i32c(1)]);
    b.finish()
}

/// A saved value at `q` (`rest` bytes) into the var of type `ty` at `offset` of frame
/// `f`, carried as `how` says. A struct or an enum, and a var of one made optional,
/// is laid out as cells from the var's slot, and carried by its parts' names
/// ([`keyed::carry_cells`]); a list or a map of one, item by item
/// ([`keyed::decode_var`]).
fn carry_var(
    b: &mut FnBuilder,
    (ty, how): (Ty, Carry),
    prelude: &HostPrelude,
    [q, rest]: [Local; 2],
    f: Local,
    offset: u32,
) {
    match (how, ty) {
        (Carry::Same, t) if !keyed::keyed(t) => {
            let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(q)));
            decode_var(b, t, p, f, offset);
        }
        // A `T?` is a byte that says it holds one, then the `T`.
        (Carry::Optional, Ty::Opt(inner)) if !keyed::keyed(*inner) => {
            let buf = keyed::optional_bytes(b, q, rest);
            let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(buf)));
            decode_var(b, ty, p, f, offset);
        }
        (Carry::Same, t @ (Ty::List(_) | Ty::Map(_))) => {
            let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(q)));
            keyed::decode_var(b, (t, t), prelude, (p, f), offset);
        }
        (Carry::Inside(from), Ty::List(_) | Ty::Map(_)) => {
            let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(q)));
            keyed::decode_var(b, (from, ty), prelude, (p, f), offset);
        }
        _ => keyed::carry_cells(b, (ty, how), prelude, [q, rest], f, (offset, 0), None),
    }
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

/// The record of `key` in a unit's state, `n` bytes at `p`: where its bytes are and
/// their length, or `(0, 0)` when none has it, or the bytes are of no state this
/// format writes.
pub fn find_record(b: &mut FnBuilder, p: Local, n: Local, key: u64) -> [Local; 2] {
    let at = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    let len = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    let room = b.bin32(BinOp::GeU, l(n), i32c(8));
    b.if_(l(room), |b| {
        let magic = b.load(MemTy::I64, l(p), 0);
        let ours = b.bin64(BinOp::Eq, l(magic), i64c(MAGIC as i64));
        b.if_(l(ours), |b| {
            let start = b.bin32(BinOp::Add, l(p), i32c(8));
            let end = b.bin32(BinOp::Add, l(p), l(n));
            let r = b.call_fn(
                FIND,
                vec![l(start), l(end), i64c(key as i64)],
                &[ValTy::I32; 2],
            );
            b.assign(at, patina_ir::Expr::Op(l(r[0])));
            b.assign(len, patina_ir::Expr::Op(l(r[1])));
        });
    });
    [at, len]
}

/// The version a unit's state, `n` bytes at `p`, records it was kept at
/// ([`VERSION_RECORD`]): 0 when it records none.
pub fn recorded_version(b: &mut FnBuilder, p: Local, n: Local) -> Local {
    let v = b.set(ValTy::I64, patina_ir::Expr::Op(i64c(0)));
    let r = find_record(b, p, n, carry::key(VERSION_RECORD));
    let whole = b.bin32(BinOp::GeU, l(r[1]), i32c(16));
    let found = b.bin32(BinOp::Ne, l(r[0]), i32c(0));
    let found = b.bin32(BinOp::And, l(found), l(whole));
    b.if_(l(found), |b| {
        let ty = b.load(MemTy::I64, l(r[0]), 0);
        let is = b.bin64(BinOp::Eq, l(ty), i64c(carry::key(VERSION_TYPE) as i64));
        b.if_(l(is), |b| {
            let kept = b.load(MemTy::I64, l(r[0]), 8);
            b.assign(v, patina_ir::Expr::Op(l(kept)));
        });
    });
    v
}

/// A plain value of type `ty` (a number, a bool or text, as
/// [`crate::generic::releases::old_readable`] says) read at `q`, as a record keeps it:
/// its flat values. Text is left where it is.
pub fn read_plain(b: &mut FnBuilder, ty: Ty, q: Local) -> Vec<Local> {
    match stored(ty) {
        Stored::I64 => {
            let u = read_varint(b, q);
            let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
            let low = b.bin64(BinOp::And, l(u), i64c(1));
            let neg = b.bin64(BinOp::Sub, i64c(0), l(low));
            vec![b.bin64(BinOp::Xor, l(half), l(neg))]
        }
        Stored::F64 => vec![b.load(MemTy::F64, l(q), 0)],
        Stored::I32 => vec![read_varint32(b, q)],
        _ => {
            let n = read_varint32(b, q);
            let at = b.set(ValTy::I32, patina_ir::Expr::Op(l(q)));
            vec![at, n]
        }
    }
}

/// [`FIND`].
pub fn find() -> Function {
    let mut b = FnBuilder::new(
        FIND,
        vec![ValTy::I32, ValTy::I32, ValTy::I64],
        vec![ValTy::I32, ValTy::I32],
    );
    let (p, end, key) = (b.param(0), b.param(1), b.param(2));
    b.loop_(|b| {
        let body = b.bin32(BinOp::Add, l(p), i32c(RECORD_HEAD));
        let past = b.bin32(BinOp::LtU, l(end), l(body));
        b.if_(l(past), |b| b.ret(vec![i32c(0), i32c(0)]));
        let k = b.load(MemTy::I64, l(p), 0);
        let n = b.load(MemTy::I32, l(p), 8);
        let room = b.bin32(BinOp::Sub, l(end), l(body));
        let over = b.bin32(BinOp::LtU, l(room), l(n));
        b.if_(l(over), |b| b.ret(vec![i32c(0), i32c(0)]));
        let is = b.bin64(BinOp::Eq, l(k), l(key));
        b.if_(l(is), |b| b.ret(vec![l(body), l(n)]));
        let next = b.bin32(BinOp::Add, l(body), l(n));
        b.assign(p, patina_ir::Expr::Op(l(next)));
        b.emit(Inst::Br(0));
    });
    b.ret(vec![i32c(0), i32c(0)]);
    b.finish()
}

/// The functions the codecs call, which a module that keeps state needs once.
pub fn runtime_fns() -> Vec<Function> {
    vec![
        crate::codec::varint_read(),
        crate::codec::varint_read_rows(),
        crate::codec::varint_write(),
        find(),
    ]
}
