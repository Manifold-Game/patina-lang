//! A map's entries in this run's memory [A5]: rows of one width side by side, in
//! the order they were put in. A row is its key's flat values (an int's one, a
//! string's pointer and length, a player's five) and then its value's, eight bytes
//! each ([`crate::lower::map_stride`]). A var holding a
//! map keeps where its rows are and how many there are; none (0) is an empty map
//! no row was ever put in.
//!
//! Sixteen bytes before the rows say how many rows there is room for, whether a loop
//! is reading them, and, for rows decoded from a part, which row is the first a run
//! changed and where each decoded row's bytes are ([`HEADER`]). A change is made in
//! place when the rows are not being read and there is room; else it is made in new
//! rows (the old ones stay as they were for the loop that reads them), with room to
//! grow. So a loop over the map reads the rows it began with, whatever its body does
//! to the map, and a run that changes the map many times copies it rarely.
//!
//! Writing the map back into its part, the rows before the first changed one are
//! the bytes they were decoded from, copied: a run that adds an entry encodes that
//! entry alone, and one that takes one out encodes the rows after it.
//!
//! These functions are in a module only when its code calls them ([`used`]): a
//! mod with no map carries none of them.

use std::collections::BTreeSet;

use crate::build::{FnBuilder, i32c, l};
use crate::{BinOp, Callee, Expr, Function, Inst, MemTy, ValTy, runtime};

/// The bytes before a map's rows: how many rows there is room for ([`CAP_AT`]),
/// whether a loop reads them ([`READ_AT`], 1 when one does), the first row a run
/// changed since they were decoded ([`LOW_AT`]), and where the decoded rows' bytes
/// are ([`TABLE_AT`]: the address of each row's first byte in the part the run
/// started from, and one past the last; 0 for rows not decoded from a part). Each a
/// `u32`, from the header's start (`rows - HEADER`).
pub const HEADER: i32 = 16;
pub const CAP_AT: u32 = 0;
pub const READ_AT: u32 = 4;
pub const LOW_AT: u32 = 8;
pub const TABLE_AT: u32 = 12;

/// `find(rows, n, stride, key) -> at`: the row whose key is `key`, or -1.
pub const FIND: &str = "patina.map.find";
/// `find_text(rows, n, stride, ptr, len) -> at`: the row whose string key has
/// these bytes, or -1 [rung 13].
pub const FIND_TEXT: &str = "patina.map.find_text";
/// `find_player(rows, n, stride, high, low) -> at`: the row whose player key has
/// this lasting id, or -1 [rung 13].
pub const FIND_PLAYER: &str = "patina.map.find_player";
/// `room(rows, n, stride, extra) -> rows`: the rows, this run's to change in
/// place, with room for `extra` more after them: the same rows when they are,
/// else new ones holding them.
pub const ROOM: &str = "patina.map.room";
/// `cut(rows, n, stride, at) -> rows`: [`ROOM`]'s rows with row `at` taken out,
/// the rows after it one place down.
pub const CUT: &str = "patina.map.cut";
/// `column(rows, n, stride, offset, width, out) -> list`: `width` bytes at
/// `offset` of each row, in a list of rows `out` bytes apart.
pub const COLUMN: &str = "patina.map.column";

/// Every map function.
pub fn functions() -> Vec<Function> {
    vec![find(), find_text(), find_player(), room(), cut(), column()]
}

/// The map functions that `fns` call, for a module to carry: those named, and
/// what they call.
pub fn used(fns: &[Function]) -> Vec<Function> {
    let mut called = BTreeSet::new();
    for f in fns {
        let mut lists: Vec<&[Inst]> = vec![&f.body];
        while let Some(list) = lists.pop() {
            for i in list {
                match i {
                    Inst::Call {
                        callee: Callee::Func(name),
                        ..
                    } if name.starts_with("patina.map.") => {
                        called.insert(name.clone());
                    }
                    Inst::Block(b) | Inst::Loop(b) => lists.push(b),
                    Inst::If {
                        then, otherwise, ..
                    } => {
                        lists.push(then);
                        lists.push(otherwise);
                    }
                    _ => {}
                }
            }
        }
    }
    // `cut` makes its rows with `room`.
    if called.contains(CUT) {
        called.insert(ROOM.to_string());
    }
    functions()
        .into_iter()
        .filter(|f| called.contains(&f.name))
        .collect()
}

fn find() -> Function {
    let mut b = FnBuilder::new(
        FIND,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64],
        vec![ValTy::I32],
    );
    let (rows, n, stride, key) = (b.param(0), b.param(1), b.param(2), b.param(3));
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let at = b.set(ValTy::I32, Expr::Op(l(rows)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let k = b.load(MemTy::I64, l(at), 0);
        let same = b.bin64(BinOp::Eq, l(k), l(key));
        b.if_(l(same), |b| b.ret(vec![l(i)]));
        b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), l(stride)));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    b.ret(vec![i32c(-1)]);
    b.finish()
}

/// A string key is its pointer and length, in the row's first two cells.
fn find_text() -> Function {
    let mut b = FnBuilder::new(
        FIND_TEXT,
        vec![ValTy::I32; 5],
        vec![ValTy::I32],
    );
    let (rows, n, stride) = (b.param(0), b.param(1), b.param(2));
    let (ptr, len) = (b.param(3), b.param(4));
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let at = b.set(ValTy::I32, Expr::Op(l(rows)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let kp = b.load(MemTy::I32, l(at), 0);
        let kl = b.load(MemTy::I32, l(at), 8);
        let same = b.call_fn(
            runtime::STR_EQ,
            vec![l(kp), l(kl), l(ptr), l(len)],
            &[ValTy::I32],
        )[0];
        b.if_(l(same), |b| b.ret(vec![l(i)]));
        b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), l(stride)));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    b.ret(vec![i32c(-1)]);
    b.finish()
}

/// A player key is their five values; their lasting id is the second and third.
fn find_player() -> Function {
    let mut b = FnBuilder::new(
        FIND_PLAYER,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64, ValTy::I64],
        vec![ValTy::I32],
    );
    let (rows, n, stride) = (b.param(0), b.param(1), b.param(2));
    let (high, low) = (b.param(3), b.param(4));
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let at = b.set(ValTy::I32, Expr::Op(l(rows)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let h = b.load(MemTy::I64, l(at), 8);
        let lo = b.load(MemTy::I64, l(at), 16);
        let sh = b.bin64(BinOp::Eq, l(h), l(high));
        let sl = b.bin64(BinOp::Eq, l(lo), l(low));
        let same = b.bin32(BinOp::And, l(sh), l(sl));
        b.if_(l(same), |b| b.ret(vec![l(i)]));
        b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), l(stride)));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    b.ret(vec![i32c(-1)]);
    b.finish()
}

fn room() -> Function {
    let mut b = FnBuilder::new(
        ROOM,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let (rows, n, stride, extra) = (b.param(0), b.param(1), b.param(2), b.param(3));
    let want = b.bin32(BinOp::Add, l(n), l(extra));
    // Rows of this run's, not read by a loop, with room: changed where they are.
    let some = b.bin32(BinOp::Ne, l(rows), i32c(0));
    b.if_(l(some), |b| {
        let at = b.bin32(BinOp::Sub, l(rows), i32c(HEADER));
        let cap = b.load(MemTy::I32, l(at), CAP_AT);
        let read = b.load(MemTy::I32, l(at), READ_AT);
        let fits = b.bin32(BinOp::GeU, l(cap), l(want));
        let free = b.un(crate::UnOp::Eqz, ValTy::I32, l(read));
        let both = b.bin32(BinOp::And, l(fits), l(free));
        b.if_(l(both), |b| b.ret(vec![l(rows)]));
    });
    // New rows: room for twice as many, and at least four.
    let twice = b.bin32(BinOp::Mul, l(want), i32c(2));
    let cap = b.set(ValTy::I32, Expr::Op(l(twice)));
    let small = b.bin32(BinOp::LtS, l(cap), i32c(4));
    b.if_(l(small), |b| b.assign(cap, Expr::Op(i32c(4))));
    let bytes = b.bin32(BinOp::Mul, l(cap), l(stride));
    let size = b.bin32(BinOp::Add, l(bytes), i32c(HEADER));
    let base = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    b.store(MemTy::I32, l(base), CAP_AT, l(cap));
    b.store(MemTy::I32, l(base), READ_AT, i32c(0));
    // The new rows are the old ones moved: what was decoded, and what changed, stay
    // known. Rows from nothing were never decoded.
    b.store(MemTy::I32, l(base), LOW_AT, i32c(0));
    b.store(MemTy::I32, l(base), TABLE_AT, i32c(0));
    b.if_(l(some), |b| {
        let old = b.bin32(BinOp::Sub, l(rows), i32c(HEADER));
        let low = b.load(MemTy::I32, l(old), LOW_AT);
        let table = b.load(MemTy::I32, l(old), TABLE_AT);
        b.store(MemTy::I32, l(base), LOW_AT, l(low));
        b.store(MemTy::I32, l(base), TABLE_AT, l(table));
    });
    let new = b.bin32(BinOp::Add, l(base), i32c(HEADER));
    let used = b.bin32(BinOp::Mul, l(n), l(stride));
    b.emit(Inst::Copy {
        dst: l(new),
        src: l(rows),
        len: l(used),
    });
    b.ret(vec![l(new)]);
    b.finish()
}

fn cut() -> Function {
    let mut b = FnBuilder::new(
        CUT,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let (rows, n, stride, at) = (b.param(0), b.param(1), b.param(2), b.param(3));
    let own = b.call_fn(ROOM, vec![l(rows), l(n), l(stride), i32c(0)], &[ValTy::I32])[0];
    // From row `at` on, the rows are not the ones decoded.
    changed_from(&mut b, own, at);
    // The rows after it, one place down (`memory.copy` moves overlapping bytes).
    let before = b.bin32(BinOp::Mul, l(at), l(stride));
    let to = b.bin32(BinOp::Add, l(own), l(before));
    let from = b.bin32(BinOp::Add, l(to), l(stride));
    let after = b.bin32(BinOp::Sub, l(n), l(at));
    let after = b.bin32(BinOp::Sub, l(after), i32c(1));
    let len = b.bin32(BinOp::Mul, l(after), l(stride));
    b.emit(Inst::Copy {
        dst: l(to),
        src: l(from),
        len: l(len),
    });
    b.ret(vec![l(own)]);
    b.finish()
}

/// Note that `rows`' row `at` and those after it are not as they were decoded
/// ([`LOW_AT`]).
pub fn changed_from(b: &mut FnBuilder, rows: crate::Local, at: crate::Local) {
    let header = b.bin32(BinOp::Sub, l(rows), i32c(HEADER));
    let low = b.load(MemTy::I32, l(header), LOW_AT);
    let lower = b.bin32(BinOp::LtU, l(at), l(low));
    b.if_(l(lower), |b| b.store(MemTy::I32, l(header), LOW_AT, l(at)));
}

fn column() -> Function {
    let mut b = FnBuilder::new(COLUMN, vec![ValTy::I32; 6], vec![ValTy::I32]);
    let (rows, n, stride, offset, width, out) = (
        b.param(0),
        b.param(1),
        b.param(2),
        b.param(3),
        b.param(4),
        b.param(5),
    );
    let size = b.bin32(BinOp::Mul, l(n), l(out));
    let new = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let from = b.bin32(BinOp::Add, l(rows), l(offset));
    let to = b.set(ValTy::I32, Expr::Op(l(new)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        b.emit(Inst::Copy {
            dst: l(to),
            src: l(from),
            len: l(width),
        });
        b.assign(from, Expr::Bin(BinOp::Add, ValTy::I32, l(from), l(stride)));
        b.assign(to, Expr::Bin(BinOp::Add, ValTy::I32, l(to), l(out)));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    b.ret(vec![l(new)]);
    b.finish()
}
