//! A time a data file holds (R8-5; the owner's decision, 2026-12-05): written as code
//! writes one, in a string (`repeat: Every("1d")`, `"12h"`, `"1.5s"`). The engine's
//! schema holds the text (`String`), the build checks its spelling
//! (`patina_sema::data::data_time`, P0611), and the guest reads it as a time, in
//! seconds, as a `time` is held.
//!
//! Only the data wire spells a time so: the engine's canonical bytes of a kind's
//! entries, and of a struct a trait value names. A unit's state, a call's
//! arguments and a save hold a time as its float. The codec's generation says which
//! it is writing with [`data_wire`]: the data codec's functions turn it on while
//! they are made.

use std::cell::Cell;

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Expr, Function, Inst, MemTy, Operand, UnOp, ValTy, runtime};

/// `patina.data.time(text, len) -> seconds`: a data file's time read from its text.
/// Text that is no time fails the run in words: only a data pack no build checked
/// can hold one.
pub const READ: &str = "patina.data.time";

/// `patina.data.time_text(seconds) -> (text, len)`: a time as a data file writes it,
/// in whole milliseconds (`"86400000ms"`), for a struct handed to another mod as its
/// canonical bytes.
pub const WRITE: &str = "patina.data.time_text";

/// The most bytes [`WRITE`]'s text takes in the canonical bytes: its length's
/// varint, twenty digits and a sign, and `ms`.
pub const MOST: i32 = 2 + 21 + 2;

thread_local! {
    static WIRE: Cell<bool> = const { Cell::new(false) };
}

/// Whether the codec being generated writes the data wire, where a time is text.
pub fn on() -> bool {
    WIRE.with(Cell::get)
}

/// The data wire, while the guard lives: what the codec generates meanwhile reads and
/// writes a time as its text.
pub struct DataWire(bool);

/// Turn the data wire on until the guard is dropped.
pub fn data_wire() -> DataWire {
    DataWire(WIRE.with(|w| w.replace(true)))
}

impl Drop for DataWire {
    fn drop(&mut self) {
        let was = self.0;
        WIRE.with(|w| w.set(was));
    }
}

/// [`READ`]: a `-` for a time before now, which only [`WRITE`] writes, then digits (`_` between them skipped), at most one `.` and more digits, then
/// `ms`, `s`, `min`, `h` or `d`, as the build checks it. The number is read whole,
/// its point counted, and divided once.
pub fn read_fn(m: &mut patina_ir::Module) -> Function {
    let mut b = FnBuilder::new(READ, vec![ValTy::I32, ValTy::I32], vec![ValTy::F64]);
    let (text, len) = (b.param(0), b.param(1));
    let whole = b.set(ValTy::I64, Expr::Op(i64c(0)));
    let digits = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let point = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let scale = b.set(ValTy::I64, Expr::Op(i64c(1)));
    let first = b.load(MemTy::U8, l(text), 0);
    let some = b.bin32(BinOp::GtS, l(len), i32c(0));
    let minus = b.bin32(BinOp::Eq, l(first), i32c(b'-' as i32));
    let minus = b.bin32(BinOp::And, l(some), l(minus));
    let i = b.set(ValTy::I32, Expr::Op(l(minus)));
    b.loop_(|b| {
        let past = b.bin32(BinOp::GeS, l(i), l(len));
        b.emit(Inst::BrIf(l(past), 1));
        let at = b.bin32(BinOp::Add, l(text), l(i));
        let c = b.load(MemTy::U8, l(at), 0);
        let d = b.bin32(BinOp::Sub, l(c), i32c(b'0' as i32));
        let is_digit = b.bin32(BinOp::LtU, l(d), i32c(10));
        let is_sep = b.bin32(BinOp::Eq, l(c), i32c(b'_' as i32));
        let dot = b.bin32(BinOp::Eq, l(c), i32c(b'.' as i32));
        let first_dot = {
            let none_yet = b.un(UnOp::Eqz, ValTy::I32, l(point));
            b.bin32(BinOp::And, l(dot), l(none_yet))
        };
        let goes_on = {
            let a = b.bin32(BinOp::Or, l(is_digit), l(is_sep));
            b.bin32(BinOp::Or, l(a), l(first_dot))
        };
        let stop = b.un(UnOp::Eqz, ValTy::I32, l(goes_on));
        b.emit(Inst::BrIf(l(stop), 1));
        b.if_(l(is_digit), |b| {
            let d64 = b.un(UnOp::ExtendU, ValTy::I32, l(d));
            let ten = b.bin64(BinOp::Mul, l(whole), i64c(10));
            b.assign(whole, Expr::Bin(BinOp::Add, ValTy::I64, l(ten), l(d64)));
            b.assign(
                digits,
                Expr::Bin(BinOp::Add, ValTy::I32, l(digits), i32c(1)),
            );
            b.if_(l(point), |b| {
                b.assign(scale, Expr::Bin(BinOp::Mul, ValTy::I64, l(scale), i64c(10)));
            });
        });
        b.if_(l(first_dot), |b| b.assign(point, Expr::Op(i32c(1))));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    b.if_(l(minus), |b| {
        b.assign(whole, Expr::Bin(BinOp::Sub, ValTy::I64, i64c(0), l(whole)));
    });
    // The unit: the rest of the text, whole.
    let unit = b.bin32(BinOp::Add, l(text), l(i));
    let unit_len = b.bin32(BinOp::Sub, l(len), l(i));
    let some = b.bin32(BinOp::GtS, l(digits), i32c(0));
    let n = b.un(UnOp::I64ToF64, ValTy::I64, l(whole));
    let s = b.un(UnOp::I64ToF64, ValTy::I64, l(scale));
    let secs = b.set(ValTy::F64, Expr::Bin(BinOp::DivS, ValTy::F64, l(n), l(s)));
    let units: [(&str, f64); 5] = [
        ("ms", 0.001),
        ("s", 1.0),
        ("min", 60.0),
        ("h", 3600.0),
        ("d", 86400.0),
    ];
    for (name, per) in units {
        let d = m.data(name.as_bytes().to_vec());
        let is = b.call_fn(
            runtime::STR_EQ,
            vec![
                l(unit),
                l(unit_len),
                Operand::Data(d),
                i32c(name.len() as i32),
            ],
            &[ValTy::I32],
        )[0];
        let take = b.bin32(BinOp::And, l(is), l(some));
        b.if_(l(take), |b| {
            let v = b.set(
                ValTy::F64,
                Expr::Bin(BinOp::Mul, ValTy::F64, l(secs), Operand::F64(per.to_bits())),
            );
            b.ret(vec![l(v)]);
        });
    }
    let why = m.data(NO_TIME.as_bytes().to_vec());
    b.call_fn(
        crate::entries::FAIL_HERE,
        vec![Operand::Data(why), i32c(NO_TIME.len() as i32)],
        &[],
    );
    b.ret(vec![Operand::F64(0f64.to_bits())]);
    b.finish()
}

/// What a run that reads a data file's time that is no time fails with.
const NO_TIME: &str = "a data file holds a time that is no time: a number and `ms`, `s`, `min`, `h` or `d`, as \"1d\"";

/// [`WRITE`]: the time in whole milliseconds, nearest, and `ms`.
pub fn write_fn() -> Function {
    let mut b = FnBuilder::new(WRITE, vec![ValTy::F64], vec![ValTy::I32, ValTy::I32]);
    let secs = b.param(0);
    let ms = b.set(
        ValTy::F64,
        Expr::Bin(
            BinOp::Mul,
            ValTy::F64,
            l(secs),
            Operand::F64(1000f64.to_bits()),
        ),
    );
    let up = b.set(
        ValTy::F64,
        Expr::Bin(
            BinOp::Add,
            ValTy::F64,
            l(ms),
            Operand::F64(0.5f64.to_bits()),
        ),
    );
    let down = b.un(UnOp::FFloor, ValTy::F64, l(up));
    let whole = b.un(UnOp::F64ToI64, ValTy::F64, l(down));
    let digits = b.call_fn(
        runtime::INT_TO_STR,
        vec![l(whole)],
        &[ValTy::I32, ValTy::I32],
    );
    let n = b.bin32(BinOp::Add, l(digits[1]), i32c(2));
    let out = b.call_fn(runtime::ALLOC, vec![l(n), i32c(1)], &[ValTy::I32])[0];
    b.emit(Inst::Copy {
        dst: l(out),
        src: l(digits[0]),
        len: l(digits[1]),
    });
    let tail = b.bin32(BinOp::Add, l(out), l(digits[1]));
    b.store(MemTy::U8, l(tail), 0, i32c(b'm' as i32));
    b.store(MemTy::U8, l(tail), 1, i32c(b's' as i32));
    b.ret(vec![l(out), l(n)]);
    b.finish()
}
