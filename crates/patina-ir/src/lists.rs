//! A list's functions that are not written in place where they are used
//! [T3; lang-core-2]. A list is where its rows are in this run's memory and how many
//! there are; copying a list shares its rows. A row is written after its list is made
//! only by `xs[i] = v` on a `var` local that alone holds its rows; any other change
//! makes new ones, except that [`PUSH`] grows rows that end the heap. These are in a
//! module only
//! when its code calls them ([`used`]): a mod with no such list carries none.
//!
//! - [`PUSH`] puts one more row after a list's last. When the rows end where the
//!   run's heap does, the row goes there, so a list that grows one item at a time
//!   is not copied each time: no other holder of the rows can see past its own
//!   count, and the heap's next allocation is past the new row. Otherwise the rows
//!   are copied to the heap's end first.
//! - [`SORT_INT`], [`SORT_FLOAT`] and [`SORT_TEXT`] put a list's item numbers in the
//!   order of their keys, least first, keeping the order of equal keys (a merge
//!   sort from the bottom up: n log n compares, two arrays of n numbers). A float
//!   that is not a number goes after every number.

use std::collections::BTreeSet;

use crate::build::{FnBuilder, i32c, l};
use crate::{
    BinOp, Callee, Expr, Function, HEAP, Inst, Local, MemTy, Operand, UnOp, ValTy, runtime,
};

/// `push(rows, n, stride) -> rows`: where a list one row longer has its rows (the
/// new row, at `rows + n * stride`, is the caller's to write).
pub const PUSH: &str = "patina.list.push";
/// `sort(keys, order, spare, n) -> order`: `order` (n item numbers, an `i32` each,
/// `0..n` on entry) put in the order of `keys` (an `i64` per item, eight bytes
/// apart); `spare` is room for as many. Gives where the sorted numbers are: `order`
/// or `spare`.
pub const SORT_INT: &str = "patina.list.sort_int";
/// [`SORT_INT`] with an `f64` key per item.
pub const SORT_FLOAT: &str = "patina.list.sort_float";
/// [`SORT_INT`] with a string key per item: where its bytes are and how many, two
/// `i32`s, eight bytes an item. Strings are in the order of their bytes, which is
/// the order of their Unicode scalar values; a string that starts another is first.
pub const SORT_TEXT: &str = "patina.list.sort_text";
/// `text_less(a, a_len, b, b_len) -> i32`: whether string `a` goes before `b`.
pub const TEXT_LESS: &str = "patina.list.text_less";

/// Every list function.
pub fn functions() -> Vec<Function> {
    vec![
        push(),
        sort(SORT_INT, Key::Int),
        sort(SORT_FLOAT, Key::Float),
        sort(SORT_TEXT, Key::Text),
        text_less(),
    ]
}

/// The list functions that `fns` call, for a module to carry: those named, and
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
                    } if name.starts_with("patina.list.") => {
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
    if called.contains(SORT_TEXT) {
        called.insert(TEXT_LESS.to_string());
    }
    functions()
        .into_iter()
        .filter(|f| called.contains(&f.name))
        .collect()
}

fn push() -> Function {
    push_fn(false)
}

/// [`PUSH`] in a module that keeps memory between calls ([`runtime::Kept`]): there
/// the heap's next allocation may start past the kept region, so a row is put after
/// the rows only when the allocation is where they end (criterion 4's C06).
pub fn kept_push() -> Function {
    push_fn(true)
}

fn push_fn(kept: bool) -> Function {
    let mut b = FnBuilder::new(PUSH, vec![ValTy::I32; 3], vec![ValTy::I32]);
    let (rows, n, stride) = (b.param(0), b.param(1), b.param(2));
    let used = b.bin32(BinOp::Mul, l(n), l(stride));
    let end = b.bin32(BinOp::Add, l(rows), l(used));
    let some = b.bin32(BinOp::Ne, l(rows), i32c(0));
    let top = b.bin32(BinOp::Eq, l(end), Operand::Global(HEAP));
    let grows = b.bin32(BinOp::And, l(some), l(top));
    // At the heap's end: the next row is the next allocation.
    b.if_(l(grows), |b| {
        let at = b.call_fn(runtime::ALLOC, vec![l(stride), i32c(8)], &[ValTy::I32])[0];
        if kept {
            let after = b.bin32(BinOp::Eq, l(at), l(end));
            b.if_(l(after), |b| b.ret(vec![l(rows)]));
        } else {
            b.ret(vec![l(rows)]);
        }
    });
    let bytes = b.bin32(BinOp::Add, l(used), l(stride));
    let new = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
    b.emit(Inst::Copy {
        dst: l(new),
        src: l(rows),
        len: l(used),
    });
    b.ret(vec![l(new)]);
    b.finish()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Key {
    Int,
    Float,
    Text,
}

/// Whether the key at `a` goes before the key at `b` (each the address of an
/// item's eight bytes of key).
fn less(b: &mut FnBuilder, key: Key, a: Local, at_b: Local) -> Local {
    match key {
        Key::Int => {
            let x = b.load(MemTy::I64, l(a), 0);
            let y = b.load(MemTy::I64, l(at_b), 0);
            b.bin64(BinOp::LtS, l(x), l(y))
        }
        Key::Float => {
            // A number before a float that is none, and numbers by size.
            let x = b.load(MemTy::F64, l(a), 0);
            let y = b.load(MemTy::F64, l(at_b), 0);
            let x_number = b.set(ValTy::I32, Expr::Bin(BinOp::Eq, ValTy::F64, l(x), l(x)));
            let y_none = b.set(ValTy::I32, Expr::Bin(BinOp::Ne, ValTy::F64, l(y), l(y)));
            let below = b.set(ValTy::I32, Expr::Bin(BinOp::LtS, ValTy::F64, l(x), l(y)));
            let either = b.bin32(BinOp::Or, l(y_none), l(below));
            b.bin32(BinOp::And, l(x_number), l(either))
        }
        Key::Text => {
            let (pa, la) = (b.load(MemTy::I32, l(a), 0), b.load(MemTy::I32, l(a), 4));
            let (pb, lb) = (
                b.load(MemTy::I32, l(at_b), 0),
                b.load(MemTy::I32, l(at_b), 4),
            );
            b.call_fn(TEXT_LESS, vec![l(pa), l(la), l(pb), l(lb)], &[ValTy::I32])[0]
        }
    }
}

fn add(b: &mut FnBuilder, x: Local, by: Operand) {
    b.assign(x, Expr::Bin(BinOp::Add, ValTy::I32, l(x), by));
}

/// `min(a, b)` of two `i32`s.
fn min(b: &mut FnBuilder, a: Local, c: Local) -> Local {
    let out = b.set(ValTy::I32, Expr::Op(l(a)));
    let lower = b.bin32(BinOp::LtS, l(c), l(a));
    b.if_(l(lower), |b| b.assign(out, Expr::Op(l(c))));
    out
}

fn sort(name: &str, key: Key) -> Function {
    let mut b = FnBuilder::new(name, vec![ValTy::I32; 4], vec![ValTy::I32]);
    let (keys, order, spare, n) = (b.param(0), b.param(1), b.param(2), b.param(3));
    let src = b.set(ValTy::I32, Expr::Op(l(order)));
    let dst = b.set(ValTy::I32, Expr::Op(l(spare)));
    let width = b.set(ValTy::I32, Expr::Op(i32c(1)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(width), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let lo = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(lo), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let up = b.bin32(BinOp::Add, l(lo), l(width));
            let mid = min(b, up, n);
            let up2 = b.bin32(BinOp::Add, l(mid), l(width));
            let hi = min(b, up2, n);
            let i = b.set(ValTy::I32, Expr::Op(l(lo)));
            let j = b.set(ValTy::I32, Expr::Op(l(mid)));
            let k = b.set(ValTy::I32, Expr::Op(l(lo)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeS, l(k), l(hi));
                b.emit(Inst::BrIf(l(done), 1));
                // The right run's next goes first only when its key is less: equal
                // keys keep their order.
                let right_left = b.bin32(BinOp::LtS, l(j), l(hi));
                let left_done = b.bin32(BinOp::GeS, l(i), l(mid));
                let take = b.set(ValTy::I32, Expr::Op(l(left_done)));
                let both = b.un(UnOp::Eqz, ValTy::I32, l(left_done));
                let both = b.bin32(BinOp::And, l(both), l(right_left));
                b.if_(l(both), |b| {
                    let at_i = b.bin32(BinOp::Mul, l(i), i32c(4));
                    let at_i = b.bin32(BinOp::Add, l(src), l(at_i));
                    let item_i = b.load(MemTy::I32, l(at_i), 0);
                    let at_j = b.bin32(BinOp::Mul, l(j), i32c(4));
                    let at_j = b.bin32(BinOp::Add, l(src), l(at_j));
                    let item_j = b.load(MemTy::I32, l(at_j), 0);
                    let key_i = b.bin32(BinOp::Mul, l(item_i), i32c(8));
                    let key_i = b.bin32(BinOp::Add, l(keys), l(key_i));
                    let key_j = b.bin32(BinOp::Mul, l(item_j), i32c(8));
                    let key_j = b.bin32(BinOp::Add, l(keys), l(key_j));
                    let lt = less(b, key, key_j, key_i);
                    b.assign(take, Expr::Op(l(lt)));
                });
                let to = b.bin32(BinOp::Mul, l(k), i32c(4));
                let to = b.bin32(BinOp::Add, l(dst), l(to));
                b.if_else(
                    l(take),
                    |b| {
                        let from = b.bin32(BinOp::Mul, l(j), i32c(4));
                        let from = b.bin32(BinOp::Add, l(src), l(from));
                        let v = b.load(MemTy::I32, l(from), 0);
                        b.store(MemTy::I32, l(to), 0, l(v));
                        add(b, j, i32c(1));
                    },
                    |b| {
                        let from = b.bin32(BinOp::Mul, l(i), i32c(4));
                        let from = b.bin32(BinOp::Add, l(src), l(from));
                        let v = b.load(MemTy::I32, l(from), 0);
                        b.store(MemTy::I32, l(to), 0, l(v));
                        add(b, i, i32c(1));
                    },
                );
                add(b, k, i32c(1));
                b.emit(Inst::Br(0));
            });
            let twice = b.bin32(BinOp::Mul, l(width), i32c(2));
            add(b, lo, l(twice));
            b.emit(Inst::Br(0));
        });
        // The merged runs are the next pass's source.
        let was = b.set(ValTy::I32, Expr::Op(l(src)));
        b.assign(src, Expr::Op(l(dst)));
        b.assign(dst, Expr::Op(l(was)));
        b.assign(width, Expr::Bin(BinOp::Mul, ValTy::I32, l(width), i32c(2)));
        b.emit(Inst::Br(0));
    });
    b.ret(vec![l(src)]);
    b.finish()
}

fn text_less() -> Function {
    let mut b = FnBuilder::new(TEXT_LESS, vec![ValTy::I32; 4], vec![ValTy::I32]);
    let (pa, la, pb, lb) = (b.param(0), b.param(1), b.param(2), b.param(3));
    let m = min(&mut b, la, lb);
    let t = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(t), l(m));
        b.emit(Inst::BrIf(l(done), 1));
        let at_a = b.bin32(BinOp::Add, l(pa), l(t));
        let ca = b.load(MemTy::U8, l(at_a), 0);
        let at_b = b.bin32(BinOp::Add, l(pb), l(t));
        let cb = b.load(MemTy::U8, l(at_b), 0);
        let differ = b.bin32(BinOp::Ne, l(ca), l(cb));
        b.if_(l(differ), |b| {
            let lt = b.bin32(BinOp::LtU, l(ca), l(cb));
            b.ret(vec![l(lt)]);
        });
        add(b, t, i32c(1));
        b.emit(Inst::Br(0));
    });
    let shorter = b.bin32(BinOp::LtS, l(la), l(lb));
    b.ret(vec![l(shorter)]);
    b.finish()
}
