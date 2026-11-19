//! What a `string` is asked that takes a loop [C02]: its length, a search, the
//! white space trimmed off its ends, its first or last characters, its pieces, and
//! its ASCII letters' case. `starts_with`, `after`, `ends_with` and `before` need no
//! loop of their own and are lowered in place, onto [`runtime::STR_EQ`].
//!
//! A string is where its bytes are and how many. Counts are in characters (Unicode
//! scalar values): a byte that isn't a continuation byte (`10xxxxxx`) starts one.
//! So no slice cuts a character in half, and the result is the same on every host:
//! nothing here asks the host or reads a table.
//!
//! The bytes need not be UTF-8 (a request's values are the client's bytes, unread
//! by the engine): every function here is total on any bytes. Nothing reads outside
//! the string and nothing traps; what a malformed character gives is unspecified
//! but the same everywhere.
//!
//! Named `patina.rt.str_*`: they are the runtime's, calling nothing of the host's
//! (`timers::reaches` reads that prefix so). Each is in a module only when its code
//! calls it ([`used`]): a mod that asks a string none of these carries none of them.

use std::collections::BTreeSet;

use crate::build::{FnBuilder, i32c, i64c, l};
use crate::{BinOp, Callee, Expr, Function, Inst, Local, MemTy, UnOp, ValTy, runtime};

/// `str_length(p, len) -> i64`: how many characters.
pub const LENGTH: &str = "patina.rt.str_length";
/// `str_find(p, len, xp, xlen, from) -> at`: the first byte at or after `from` where
/// `x`'s bytes are, or -1. `from` is at most `len`.
pub const FIND: &str = "patina.rt.str_find";
/// `str_trim(p, len) -> (p, len)`: without Unicode white space at either end.
pub const TRIM: &str = "patina.rt.str_trim";
/// `str_first(p, len, n: i64) -> (p, len)`: the first `n` characters; all of them
/// when there are fewer, none when `n` is not above zero.
pub const FIRST: &str = "patina.rt.str_first";
/// `str_last(p, len, n: i64) -> (p, len)`: the last `n` characters, likewise.
pub const LAST: &str = "patina.rt.str_last";
/// `str_split(p, len, xp, xlen) -> (rows, n)`: a list of the pieces between each `x`
/// (16-byte rows: a piece's pointer at 0, its length at 8, as a list of strings is
/// laid out, `lower::list_stride`); each character on its own when `x` is empty.
pub const SPLIT: &str = "patina.rt.str_split";
/// `str_case(p, len, from, to, add) -> (p, len)`: a new string, each byte from
/// `from` to `to` with `add` added: `A`–`Z` to `a`–`z` is `(65, 90, 32)`.
pub const CASE: &str = "patina.rt.str_case";

/// Every one, as the interpreter's front puts them all in.
pub fn functions() -> Vec<Function> {
    vec![length(), find(), trim(), first(), last(), split(), case()]
}

/// The functions `fns` call, and those they call in turn, and no others.
pub fn used(fns: &[Function]) -> Vec<Function> {
    let names = [LENGTH, FIND, TRIM, FIRST, LAST, SPLIT, CASE];
    let mut called = BTreeSet::new();
    for f in fns {
        let mut lists: Vec<&[Inst]> = vec![&f.body];
        while let Some(list) = lists.pop() {
            for i in list {
                match i {
                    Inst::Call {
                        callee: Callee::Func(name),
                        ..
                    } if names.contains(&name.as_str()) => {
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
    // `split` finds its separators with `find`.
    if called.contains(SPLIT) {
        called.insert(FIND.to_string());
    }
    functions()
        .into_iter()
        .filter(|f| called.contains(&f.name))
        .collect()
}

/// Whether byte `b` starts a character: it isn't `10xxxxxx`.
fn starts(b: &mut FnBuilder, byte: Local) -> Local {
    let top = b.bin32(BinOp::And, l(byte), i32c(0xC0));
    b.bin32(BinOp::Ne, l(top), i32c(0x80))
}

/// `len` as an `i64`, to compare with a count.
fn wide(b: &mut FnBuilder, len: Local) -> Local {
    b.un(UnOp::ExtendU, ValTy::I32, l(len))
}

fn length() -> Function {
    let mut b = FnBuilder::new(LENGTH, vec![ValTy::I32, ValTy::I32], vec![ValTy::I64]);
    let (p, len) = (b.param(0), b.param(1));
    let at = b.set(ValTy::I32, Expr::Op(l(p)));
    let end = b.bin32(BinOp::Add, l(p), l(len));
    let n = b.set(ValTy::I64, Expr::Op(i64c(0)));
    // Eight bytes at a time: a continuation byte has bit 7 set and bit 6 clear, so
    // `(w >> 7) & !(w >> 6)` has bit 0 of each byte set for one, and multiplying by
    // 0x0101… sums the eight bits into the top byte. Each word adds its characters.
    let ones = 0x0101_0101_0101_0101_i64;
    b.loop_(|b| {
        let room = b.bin32(BinOp::Sub, l(end), l(at));
        let short = b.bin32(BinOp::LtS, l(room), i32c(8));
        b.emit(Inst::BrIf(l(short), 1));
        let w = b.load(MemTy::I64, l(at), 0);
        let hi = b.bin64(BinOp::ShrU, l(w), i64c(7));
        let six = b.bin64(BinOp::ShrU, l(w), i64c(6));
        let not6 = b.bin64(BinOp::Xor, l(six), i64c(-1));
        let both = b.bin64(BinOp::And, l(hi), l(not6));
        let cont = b.bin64(BinOp::And, l(both), i64c(ones));
        let sum = b.bin64(BinOp::Mul, l(cont), i64c(ones));
        let k = b.bin64(BinOp::ShrU, l(sum), i64c(56));
        let chars = b.bin64(BinOp::Sub, i64c(8), l(k));
        b.assign(n, Expr::Bin(BinOp::Add, ValTy::I64, l(n), l(chars)));
        b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(8)));
        b.emit(Inst::Br(0));
    });
    // The bytes after the last word, one at a time.
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(at), l(end));
        b.emit(Inst::BrIf(l(done), 1));
        let byte = b.load(MemTy::U8, l(at), 0);
        let s = starts(b, byte);
        let s64 = b.un(UnOp::ExtendU, ValTy::I32, l(s));
        b.assign(n, Expr::Bin(BinOp::Add, ValTy::I64, l(n), l(s64)));
        b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(1)));
        b.emit(Inst::Br(0));
    });
    b.ret(vec![l(n)]);
    b.finish()
}

fn find() -> Function {
    let mut b = FnBuilder::new(
        FIND,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let (p, len, xp, xlen, from) = (b.param(0), b.param(1), b.param(2), b.param(3), b.param(4));
    // Nothing is found where it starts.
    let empty = b.un(UnOp::Eqz, ValTy::I32, l(xlen));
    b.if_(l(empty), |b| b.ret(vec![l(from)]));
    // The last place `x` could start.
    let last = b.bin32(BinOp::Sub, l(len), l(xlen));
    let first = b.load(MemTy::U8, l(xp), 0);
    let i = b.set(ValTy::I32, Expr::Op(l(from)));
    let eq = b.local(ValTy::I32);
    b.loop_(|b| {
        let past = b.bin32(BinOp::GtS, l(i), l(last));
        b.emit(Inst::BrIf(l(past), 1));
        let at = b.bin32(BinOp::Add, l(p), l(i));
        let byte = b.load(MemTy::U8, l(at), 0);
        let same = b.bin32(BinOp::Eq, l(byte), l(first));
        b.if_(l(same), |b| {
            b.emit(Inst::Call {
                callee: Callee::Func(runtime::STR_EQ.into()),
                args: vec![l(at), l(xlen), l(xp), l(xlen)],
                results: vec![eq],
            });
            b.if_(l(eq), |b| b.ret(vec![l(i)]));
        });
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    b.ret(vec![i32c(-1)]);
    b.finish()
}

/// Whether the character at `at` (before `end`) is white space, and how many bytes
/// it takes: Unicode's `White_Space`, the 25 characters Rust's `char::is_whitespace`
/// takes. Six are ASCII (tab to carriage return, and space); the rest are two or
/// three bytes. A character whose bytes run past `end` or are malformed is not
/// white space.
fn space_at(b: &mut FnBuilder, at: Local, end: Local) -> (Local, Local) {
    let yes = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let width = b.set(ValTy::I32, Expr::Op(i32c(1)));
    let b0 = b.load(MemTy::U8, l(at), 0);
    let ascii = b.bin32(BinOp::LtU, l(b0), i32c(0x80));
    b.if_else(
        l(ascii),
        |b| {
            let space = b.bin32(BinOp::Eq, l(b0), i32c(32));
            let from_tab = b.bin32(BinOp::Sub, l(b0), i32c(9));
            // `GeU` and `LtU` are what PIR has: 9..=13 is `b0 - 9 < 5`.
            let control = b.bin32(BinOp::LtU, l(from_tab), i32c(5));
            b.assign(yes, Expr::Bin(BinOp::Or, ValTy::I32, l(space), l(control)));
        },
        |b| {
            // `110xxxxx` leads two bytes, `1110xxxx` three, `11110xxx` four. A
            // four-byte character is never white space; a stray continuation byte
            // is one byte that isn't.
            let two = b.bin32(BinOp::Eq, l(b0), i32c(0xC2));
            let lead3 = b.bin32(BinOp::And, l(b0), i32c(0xF0));
            let three = b.bin32(BinOp::Eq, l(lead3), i32c(0xE0));
            let lead2 = b.bin32(BinOp::And, l(b0), i32c(0xE0));
            let any_two = b.bin32(BinOp::Eq, l(lead2), i32c(0xC0));
            let lead4 = b.bin32(BinOp::And, l(b0), i32c(0xF8));
            let any_four = b.bin32(BinOp::Eq, l(lead4), i32c(0xF0));
            // Its width, as its lead byte says, kept to the bytes there are.
            b.if_(l(any_two), |b| b.assign(width, Expr::Op(i32c(2))));
            b.if_(l(three), |b| b.assign(width, Expr::Op(i32c(3))));
            b.if_(l(any_four), |b| b.assign(width, Expr::Op(i32c(4))));
            let room = b.bin32(BinOp::Sub, l(end), l(at));
            let over = b.bin32(BinOp::GtS, l(width), l(room));
            b.if_(l(over), |b| b.assign(width, Expr::Op(i32c(1))));
            let fits = b.un(UnOp::Eqz, ValTy::I32, l(over));
            // U+0085 and U+00A0: C2 85, C2 A0.
            let two_fits = b.bin32(BinOp::And, l(two), l(fits));
            b.if_(l(two_fits), |b| {
                let b1 = b.load(MemTy::U8, l(at), 1);
                let nel = b.bin32(BinOp::Eq, l(b1), i32c(0x85));
                let nbsp = b.bin32(BinOp::Eq, l(b1), i32c(0xA0));
                b.assign(yes, Expr::Bin(BinOp::Or, ValTy::I32, l(nel), l(nbsp)));
            });
            let three_fits = b.bin32(BinOp::And, l(three), l(fits));
            b.if_(l(three_fits), |b| {
                // The character, when its continuation bytes are such: 1110aaaa
                // 10bbbbbb 10cccccc is aaaabbbbbbcccccc.
                let b1 = b.load(MemTy::U8, l(at), 1);
                let b2 = b.load(MemTy::U8, l(at), 2);
                let c1 = b.bin32(BinOp::And, l(b1), i32c(0xC0));
                let c2 = b.bin32(BinOp::And, l(b2), i32c(0xC0));
                let k1 = b.bin32(BinOp::Eq, l(c1), i32c(0x80));
                let k2 = b.bin32(BinOp::Eq, l(c2), i32c(0x80));
                let ok = b.bin32(BinOp::And, l(k1), l(k2));
                let a = b.bin32(BinOp::And, l(b0), i32c(0x0F));
                let a = b.bin32(BinOp::Shl, l(a), i32c(12));
                let m = b.bin32(BinOp::And, l(b1), i32c(0x3F));
                let m = b.bin32(BinOp::Shl, l(m), i32c(6));
                let c = b.bin32(BinOp::And, l(b2), i32c(0x3F));
                let cp = b.bin32(BinOp::Or, l(a), l(m));
                let cp = b.bin32(BinOp::Or, l(cp), l(c));
                // U+1680, U+2000–U+200A, U+2028, U+2029, U+202F, U+205F, U+3000.
                let ogham = b.bin32(BinOp::Eq, l(cp), i32c(0x1680));
                let from_en = b.bin32(BinOp::Sub, l(cp), i32c(0x2000));
                let spaces = b.bin32(BinOp::LtU, l(from_en), i32c(11));
                let line = b.bin32(BinOp::Eq, l(cp), i32c(0x2028));
                let para = b.bin32(BinOp::Eq, l(cp), i32c(0x2029));
                let narrow = b.bin32(BinOp::Eq, l(cp), i32c(0x202F));
                let math = b.bin32(BinOp::Eq, l(cp), i32c(0x205F));
                let ideo = b.bin32(BinOp::Eq, l(cp), i32c(0x3000));
                let any = b.bin32(BinOp::Or, l(ogham), l(spaces));
                let any = b.bin32(BinOp::Or, l(any), l(line));
                let any = b.bin32(BinOp::Or, l(any), l(para));
                let any = b.bin32(BinOp::Or, l(any), l(narrow));
                let any = b.bin32(BinOp::Or, l(any), l(math));
                let any = b.bin32(BinOp::Or, l(any), l(ideo));
                b.assign(yes, Expr::Bin(BinOp::And, ValTy::I32, l(any), l(ok)));
            });
        },
    );
    (yes, width)
}

fn trim() -> Function {
    let mut b = FnBuilder::new(
        TRIM,
        vec![ValTy::I32, ValTy::I32],
        vec![ValTy::I32, ValTy::I32],
    );
    let (p, len) = (b.param(0), b.param(1));
    let start = b.set(ValTy::I32, Expr::Op(l(p)));
    let end = b.bin32(BinOp::Add, l(p), l(len));
    // From the front: while a character is white space, step over it.
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(start), l(end));
        b.emit(Inst::BrIf(l(done), 1));
        let (yes, width) = space_at(b, start, end);
        let no = b.un(UnOp::Eqz, ValTy::I32, l(yes));
        b.emit(Inst::BrIf(l(no), 1));
        b.assign(start, Expr::Bin(BinOp::Add, ValTy::I32, l(start), l(width)));
        b.emit(Inst::Br(0));
    });
    // From the back: the last character starts at the last byte that starts one
    // (not before `start`); white space that ends exactly at `end` is taken off.
    let k = b.local(ValTy::I32);
    b.loop_(|b| {
        // `end <= start`, unsigned.
        let done = b.bin32(BinOp::GeU, l(start), l(end));
        b.emit(Inst::BrIf(l(done), 1));
        b.assign(k, Expr::Bin(BinOp::Sub, ValTy::I32, l(end), i32c(1)));
        b.loop_(|b| {
            let first = b.bin32(BinOp::GeU, l(start), l(k));
            b.emit(Inst::BrIf(l(first), 1));
            let byte = b.load(MemTy::U8, l(k), 0);
            let s = starts(b, byte);
            b.emit(Inst::BrIf(l(s), 1));
            b.assign(k, Expr::Bin(BinOp::Sub, ValTy::I32, l(k), i32c(1)));
            b.emit(Inst::Br(0));
        });
        let (yes, width) = space_at(b, k, end);
        let reach = b.bin32(BinOp::Add, l(k), l(width));
        let whole = b.bin32(BinOp::Eq, l(reach), l(end));
        let off = b.bin32(BinOp::And, l(yes), l(whole));
        let no = b.un(UnOp::Eqz, ValTy::I32, l(off));
        b.emit(Inst::BrIf(l(no), 1));
        b.assign(end, Expr::Op(l(k)));
        b.emit(Inst::Br(0));
    });
    let n = b.bin32(BinOp::Sub, l(end), l(start));
    b.ret(vec![l(start), l(n)]);
    b.finish()
}

/// `n` clamped: `(none, all)`, whether it asks for no character, or for at least
/// as many as there are bytes (so every character); else `n` as an `i32`.
fn clamp(b: &mut FnBuilder, n: Local, len: Local) -> (Local, Local, Local) {
    let none = b.bin64(BinOp::LeS, l(n), i64c(0));
    let wlen = wide(b, len);
    let all = b.bin64(BinOp::GeS, l(n), l(wlen));
    let narrow = b.un(UnOp::Wrap, ValTy::I64, l(n));
    (none, all, narrow)
}

fn first() -> Function {
    let mut b = FnBuilder::new(
        FIRST,
        vec![ValTy::I32, ValTy::I32, ValTy::I64],
        vec![ValTy::I32, ValTy::I32],
    );
    let (p, len, n) = (b.param(0), b.param(1), b.param(2));
    let (none, all, want) = clamp(&mut b, n, len);
    b.if_(l(none), |b| b.ret(vec![l(p), i32c(0)]));
    b.if_(l(all), |b| b.ret(vec![l(p), l(len)]));
    // Up to the byte that starts character `n + 1`.
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let seen = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(i), l(len));
        b.emit(Inst::BrIf(l(done), 1));
        let at = b.bin32(BinOp::Add, l(p), l(i));
        let byte = b.load(MemTy::U8, l(at), 0);
        let s = starts(b, byte);
        b.if_(l(s), |b| {
            let enough = b.bin32(BinOp::Eq, l(seen), l(want));
            // Out of the `if`, the loop and its block.
            b.emit(Inst::BrIf(l(enough), 2));
            b.assign(seen, Expr::Bin(BinOp::Add, ValTy::I32, l(seen), i32c(1)));
        });
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    b.ret(vec![l(p), l(i)]);
    b.finish()
}

fn last() -> Function {
    let mut b = FnBuilder::new(
        LAST,
        vec![ValTy::I32, ValTy::I32, ValTy::I64],
        vec![ValTy::I32, ValTy::I32],
    );
    let (p, len, n) = (b.param(0), b.param(1), b.param(2));
    let (none, all, want) = clamp(&mut b, n, len);
    let end = b.bin32(BinOp::Add, l(p), l(len));
    b.if_(l(none), |b| b.ret(vec![l(end), i32c(0)]));
    b.if_(l(all), |b| b.ret(vec![l(p), l(len)]));
    // Back to the byte that starts the `n`th character from the end.
    let j = b.set(ValTy::I32, Expr::Op(l(len)));
    let seen = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::LeS, l(j), i32c(0));
        b.emit(Inst::BrIf(l(done), 1));
        b.assign(j, Expr::Bin(BinOp::Sub, ValTy::I32, l(j), i32c(1)));
        let at = b.bin32(BinOp::Add, l(p), l(j));
        let byte = b.load(MemTy::U8, l(at), 0);
        let s = starts(b, byte);
        b.assign(seen, Expr::Bin(BinOp::Add, ValTy::I32, l(seen), l(s)));
        let enough = b.bin32(BinOp::Eq, l(seen), l(want));
        b.emit(Inst::BrIf(l(enough), 1));
        b.emit(Inst::Br(0));
    });
    let at = b.bin32(BinOp::Add, l(p), l(j));
    let rest = b.bin32(BinOp::Sub, l(len), l(j));
    b.ret(vec![l(at), l(rest)]);
    b.finish()
}

/// Row `k` of a list of strings: the piece's pointer at 0, its length at 8.
fn put_row(b: &mut FnBuilder, rows: Local, k: Local, ptr: Local, n: Local) {
    let off = b.bin32(BinOp::Shl, l(k), i32c(4));
    let at = b.bin32(BinOp::Add, l(rows), l(off));
    b.store(MemTy::I32, l(at), 0, l(ptr));
    b.store(MemTy::I32, l(at), 8, l(n));
}

fn split() -> Function {
    let mut b = FnBuilder::new(
        SPLIT,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32, ValTy::I32],
    );
    let (p, len, xp, xlen) = (b.param(0), b.param(1), b.param(2), b.param(3));
    let count = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let rows = b.local(ValTy::I32);
    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let empty = b.un(UnOp::Eqz, ValTy::I32, l(xlen));
    b.if_(l(empty), |b| {
        // Each character: as many rows as bytes that start one. A piece runs from
        // one such byte to the next; bytes before the first are the first piece's.
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeU, l(i), l(len));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Add, l(p), l(i));
            let byte = b.load(MemTy::U8, l(at), 0);
            let s = starts(b, byte);
            b.assign(count, Expr::Bin(BinOp::Add, ValTy::I32, l(count), l(s)));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        let none = b.un(UnOp::Eqz, ValTy::I32, l(count));
        b.if_(l(none), |b| b.ret(vec![i32c(0), i32c(0)]));
        let bytes = b.bin32(BinOp::Shl, l(count), i32c(4));
        b.emit(Inst::Call {
            callee: Callee::Func(runtime::ALLOC.into()),
            args: vec![l(bytes), i32c(8)],
            results: vec![rows],
        });
        let start = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let led = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.assign(i, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeU, l(i), l(len));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Add, l(p), l(i));
            let byte = b.load(MemTy::U8, l(at), 0);
            let s = starts(b, byte);
            b.if_(l(s), |b| {
                b.if_(l(led), |b| {
                    let from = b.bin32(BinOp::Add, l(p), l(start));
                    let n = b.bin32(BinOp::Sub, l(i), l(start));
                    put_row(b, rows, k, from, n);
                    b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
                    b.assign(start, Expr::Op(l(i)));
                });
                b.assign(led, Expr::Op(i32c(1)));
            });
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        let from = b.bin32(BinOp::Add, l(p), l(start));
        let n = b.bin32(BinOp::Sub, l(len), l(start));
        put_row(b, rows, k, from, n);
        b.ret(vec![l(rows), l(count)]);
    });
    // By a separator: count the pieces, then make the rows and write them.
    let found = b.local(ValTy::I32);
    let search = |b: &mut FnBuilder| {
        b.emit(Inst::Call {
            callee: Callee::Func(FIND.into()),
            args: vec![l(p), l(len), l(xp), l(xlen), l(i)],
            results: vec![found],
        });
    };
    b.assign(count, Expr::Op(i32c(1)));
    b.loop_(|b| {
        search(b);
        let none = b.bin32(BinOp::LtS, l(found), i32c(0));
        b.emit(Inst::BrIf(l(none), 1));
        b.assign(count, Expr::Bin(BinOp::Add, ValTy::I32, l(count), i32c(1)));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(found), l(xlen)));
        b.emit(Inst::Br(0));
    });
    let bytes = b.bin32(BinOp::Shl, l(count), i32c(4));
    b.emit(Inst::Call {
        callee: Callee::Func(runtime::ALLOC.into()),
        args: vec![l(bytes), i32c(8)],
        results: vec![rows],
    });
    b.assign(i, Expr::Op(i32c(0)));
    b.loop_(|b| {
        search(b);
        let none = b.bin32(BinOp::LtS, l(found), i32c(0));
        b.emit(Inst::BrIf(l(none), 1));
        let from = b.bin32(BinOp::Add, l(p), l(i));
        let n = b.bin32(BinOp::Sub, l(found), l(i));
        put_row(b, rows, k, from, n);
        b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(found), l(xlen)));
        b.emit(Inst::Br(0));
    });
    let from = b.bin32(BinOp::Add, l(p), l(i));
    let n = b.bin32(BinOp::Sub, l(len), l(i));
    put_row(&mut b, rows, k, from, n);
    b.ret(vec![l(rows), l(count)]);
    b.finish()
}

fn case() -> Function {
    let mut b = FnBuilder::new(
        CASE,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32, ValTy::I32],
    );
    let (p, len, from, to, add) = (b.param(0), b.param(1), b.param(2), b.param(3), b.param(4));
    let empty = b.un(UnOp::Eqz, ValTy::I32, l(len));
    b.if_(l(empty), |b| b.ret(vec![l(p), i32c(0)]));
    let out = b.call_fn(runtime::ALLOC, vec![l(len), i32c(1)], &[ValTy::I32])[0];
    let span = b.bin32(BinOp::Sub, l(to), l(from));
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(i), l(len));
        b.emit(Inst::BrIf(l(done), 1));
        let at = b.bin32(BinOp::Add, l(p), l(i));
        let byte = b.load(MemTy::U8, l(at), 0);
        let off = b.bin32(BinOp::Sub, l(byte), l(from));
        // `off <= span`, unsigned: not `span < off`.
        let past = b.bin32(BinOp::LtU, l(span), l(off));
        let inside = b.un(UnOp::Eqz, ValTy::I32, l(past));
        b.if_(l(inside), |b| {
            b.assign(byte, Expr::Bin(BinOp::Add, ValTy::I32, l(byte), l(add)));
        });
        let to_at = b.bin32(BinOp::Add, l(out), l(i));
        b.store(MemTy::U8, l(to_at), 0, l(byte));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    b.ret(vec![l(out), l(len)]);
    b.finish()
}
