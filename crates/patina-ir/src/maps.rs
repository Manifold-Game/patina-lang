//! A map's entries in this run's memory [A5]: rows of one width side by side, in
//! the order they were put in. A row is its key (an `i64`) and then its value's
//! flat values, eight bytes each ([`crate::lower::map_stride`]). A var holding a
//! map keeps where its rows are and how many there are.
//!
//! A change makes new rows (copy on write): a loop over the map reads the rows
//! as they were when it began, and nothing the loop does moves them.
//!
//! These functions are in a module only when its code calls them ([`used`]): a
//! mod with no map carries none of them.

use std::collections::BTreeSet;

use crate::build::{FnBuilder, i32c, l};
use crate::{BinOp, Callee, Expr, Function, Inst, MemTy, ValTy, runtime};

/// `find(rows, n, stride, key) -> at`: the row whose key is `key`, or -1.
pub const FIND: &str = "patina.map.find";
/// `grow(rows, n, stride, extra) -> rows`: a copy of the rows with room for
/// `extra` more after them.
pub const GROW: &str = "patina.map.grow";
/// `without(rows, n, stride, at) -> rows`: a copy of the rows, row `at` left out.
pub const WITHOUT: &str = "patina.map.without";
/// `column(rows, n, stride, offset, width, out) -> list`: `width` bytes at
/// `offset` of each row, in a list of rows `out` bytes apart.
pub const COLUMN: &str = "patina.map.column";

/// Every map function.
pub fn functions() -> Vec<Function> {
    vec![find(), grow(), without(), column()]
}

/// The map functions that `fns` call, for a module to carry.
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

fn grow() -> Function {
    let mut b = FnBuilder::new(
        GROW,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let (rows, n, stride, extra) = (b.param(0), b.param(1), b.param(2), b.param(3));
    let bytes = b.bin32(BinOp::Mul, l(n), l(stride));
    let more = b.bin32(BinOp::Mul, l(extra), l(stride));
    let size = b.bin32(BinOp::Add, l(bytes), l(more));
    let new = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    b.emit(Inst::Copy {
        dst: l(new),
        src: l(rows),
        len: l(bytes),
    });
    b.ret(vec![l(new)]);
    b.finish()
}

fn without() -> Function {
    let mut b = FnBuilder::new(
        WITHOUT,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let (rows, n, stride, at) = (b.param(0), b.param(1), b.param(2), b.param(3));
    let left = b.bin32(BinOp::Sub, l(n), i32c(1));
    let size = b.bin32(BinOp::Mul, l(left), l(stride));
    let new = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    // The rows before it, then the rows after it.
    let before = b.bin32(BinOp::Mul, l(at), l(stride));
    b.emit(Inst::Copy {
        dst: l(new),
        src: l(rows),
        len: l(before),
    });
    let after = b.bin32(BinOp::Sub, l(size), l(before));
    let to = b.bin32(BinOp::Add, l(new), l(before));
    let from = b.bin32(BinOp::Add, l(rows), l(before));
    let from = b.bin32(BinOp::Add, l(from), l(stride));
    b.emit(Inst::Copy {
        dst: l(to),
        src: l(from),
        len: l(after),
    });
    b.ret(vec![l(new)]);
    b.finish()
}

fn column() -> Function {
    let mut b = FnBuilder::new(
        COLUMN,
        vec![ValTy::I32; 6],
        vec![ValTy::I32],
    );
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
