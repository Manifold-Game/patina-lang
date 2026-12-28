//! A unit's paused calls as bytes: the section of its state after its vars, decoded
//! into the run's task table when the run starts and encoded from it when the run
//! ends.
//!
//! Little-endian, fixed widths:
//!
//! - the unit's count of starts (`u32`), then how many tasks (`u32`);
//! - each task: its id (`i64`), the tick it is due (`i64`, -1 for none), whether it
//!   waits every resume, is cancelled and has not run, and whether an event part
//!   follows (a byte each), how many frames (`u32`), and its place in the order the
//!   handle's tasks were started (`i64`), whichever of its units started them;
//! - its event part, when it has one: what it waits for of events and the event
//!   that woke it ([`super::waits::encode_part`]);
//! - each frame, outermost first: its function (`u32`), site (`u32`) and layout
//!   (`u64`), then its locals' length (`u32`) and bytes.
//!
//! A task with a frame at no wait site of the build reading it is dropped (M4); bytes
//! that end early or say more than they hold end the section there.

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::{BinOp, Expr, Function, Inst, MemTy, Operand, UnOp, ValTy, runtime};

use super::{
    AT, CANCELLED, COUNT, EVERY, FRAMES, FRESH, ID, KNOWN, PLACE, Paused, SEQ, UNIT, waits,
};
use crate::tasks::{FRAME, MAX_FRAMES};

/// `patina.generic.tasks.decode(unit, bytes, end)`: unit `unit`'s section, from
/// `bytes` up to `end`, into the table.
pub(in crate::generic) const DECODE: &str = "patina.generic.tasks.decode";
/// `patina.generic.tasks.encode(unit) -> (bytes, len)`: unit `unit`'s section, from
/// the table's kept tasks of the unit.
pub(in crate::generic) const ENCODE: &str = "patina.generic.tasks.encode";

/// A task's bytes before its frames.
const TASK_HEAD: i32 = 32;
/// A frame's bytes before its locals.
const FRAME_HEAD: i32 = 20;

/// [`DECODE`].
pub(super) fn decode(p: &Paused<'_>) -> Function {
    let mut b = FnBuilder::new(DECODE, vec![ValTy::I32; 3], vec![]);
    let (unit, at, end) = (b.param(0), b.param(1), b.param(2));
    let q = b.set(ValTy::I32, Expr::Op(l(at)));
    let left = |b: &mut FnBuilder| b.bin32(BinOp::Sub, l(end), l(q));
    let have = left(&mut b);
    let short = b.bin32(BinOp::LtS, l(have), i32c(8));
    b.if_(l(short), |b| b.ret(vec![]));
    // The unit's count of starts: ids already given are never given again.
    let count = b.load(MemTy::I32, l(q), 0);
    let count = b.un(UnOp::ExtendU, ValTy::I32, l(count));
    let off = b.bin32(BinOp::Mul, l(unit), i32c(8));
    let slot = b.bin32(BinOp::Add, Operand::Global(p.counts), l(off));
    let was = b.load(MemTy::I64, l(slot), 0);
    let more = b.bin64(BinOp::GtS, l(count), l(was));
    b.if_(l(more), |b| b.store(MemTy::I64, l(slot), 0, l(count)));
    let n = b.load(MemTy::I32, l(q), 4);
    b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(8)));
    let bad = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let t = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let kept = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(t), l(n));
        let have = left(b);
        let short = b.bin32(BinOp::LtS, l(have), i32c(TASK_HEAD));
        let stop = b.bin32(BinOp::Or, l(done), l(short));
        b.emit(Inst::BrIf(l(stop), 1));
        let id = b.load(MemTy::I64, l(q), 0);
        let wake = b.load(MemTy::I64, l(q), 8);
        let every = b.load(MemTy::U8, l(q), 16);
        let cancelled = b.load(MemTy::U8, l(q), 17);
        let fresh = b.load(MemTy::U8, l(q), 18);
        let has_part = b.load(MemTy::U8, l(q), 19);
        let nframes = b.load(MemTy::I32, l(q), 20);
        let seq = b.load(MemTy::I64, l(q), 24);
        b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(TASK_HEAD)));
        let part = waits::decode_part(b, has_part, q, end, bad);
        b.emit(Inst::BrIf(l(bad), 1));
        let none = b.bin32(BinOp::LeS, l(nframes), i32c(0));
        let many = b.bin32(BinOp::GtS, l(nframes), i32c(MAX_FRAMES));
        let wrong = b.bin32(BinOp::Or, l(none), l(many));
        b.emit(Inst::BrIf(l(wrong), 1));
        let size = b.bin32(BinOp::Mul, l(nframes), i32c(FRAME));
        let frames = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
        let known = b.set(ValTy::I32, Expr::Op(i32c(1)));
        let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(j), l(nframes));
            b.emit(Inst::BrIf(l(done), 1));
            let have = left(b);
            let short = b.bin32(BinOp::LtS, l(have), i32c(FRAME_HEAD));
            b.if_(l(short), |b| b.assign(bad, Expr::Op(i32c(1))));
            b.emit(Inst::BrIf(l(short), 1));
            let f = b.load(MemTy::I32, l(q), 0);
            let site = b.load(MemTy::I32, l(q), 4);
            let layout = b.load(MemTy::I64, l(q), 8);
            let len = b.load(MemTy::I32, l(q), 16);
            b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(FRAME_HEAD)));
            let have = left(b);
            let neg = b.bin32(BinOp::LtS, l(len), i32c(0));
            let over = b.bin32(BinOp::GtS, l(len), l(have));
            let wrong = b.bin32(BinOp::Or, l(neg), l(over));
            b.if_(l(wrong), |b| b.assign(bad, Expr::Op(i32c(1))));
            b.emit(Inst::BrIf(l(wrong), 1));
            let off = b.bin32(BinOp::Mul, l(j), i32c(FRAME));
            let e = b.bin32(BinOp::Add, l(frames), l(off));
            b.store(MemTy::I32, l(e), 0, l(f));
            b.store(MemTy::I32, l(e), 4, l(site));
            b.store(MemTy::I64, l(e), 8, l(layout));
            b.store(MemTy::I32, l(e), 16, l(q));
            b.store(MemTy::I32, l(e), 20, l(len));
            b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), l(len)));
            let at_site = b.call_fn(KNOWN, vec![l(f), l(site), l(layout)], &[ValTy::I32])[0];
            b.assign(
                known,
                Expr::Bin(BinOp::And, ValTy::I32, l(known), l(at_site)),
            );
            b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
            b.emit(Inst::Br(0));
        });
        b.emit(Inst::BrIf(l(bad), 1));
        b.if_(l(known), |b| {
            b.assign(kept, Expr::Bin(BinOp::Add, ValTy::I32, l(kept), i32c(1)));
            let rec = b.call_fn(PLACE, vec![l(seq)], &[ValTy::I32])[0];
            Paused::fill(
                b,
                rec,
                l(id),
                l(wake),
                l(unit),
                [l(every), l(cancelled), l(fresh)],
                l(frames),
                l(nframes),
            );
            waits::keep_part(b, rec, &part);
        });
        b.assign(t, Expr::Bin(BinOp::Add, ValTy::I32, l(t), i32c(1)));
        b.emit(Inst::Br(0));
    });
    // A task not kept (its code moved, or its bytes ended short) was one the host
    // was told of.
    let lost = b.bin32(BinOp::LtS, l(kept), l(n));
    b.if_(l(lost), |b| b.emit(Inst::SetGlobal(p.dropped, i32c(1))));
    b.ret(vec![]);
    b.finish()
}

/// [`ENCODE`].
pub(super) fn encode(p: &Paused<'_>) -> Function {
    let mut b = FnBuilder::new(ENCODE, vec![ValTy::I32], vec![ValTy::I32, ValTy::I32]);
    let unit = b.param(0);
    // Its tasks' size first, then the bytes.
    let size = b.set(ValTy::I32, Expr::Op(i32c(8)));
    let tasks = b.set(ValTy::I32, Expr::Op(i32c(0)));
    p.each_kept(&mut b, |b, rec, _| {
        let its = b.load(MemTy::I32, l(rec), UNIT);
        let mine = b.bin32(BinOp::Eq, l(its), l(unit));
        b.if_(l(mine), |b| {
            b.assign(tasks, Expr::Bin(BinOp::Add, ValTy::I32, l(tasks), i32c(1)));
            b.assign(
                size,
                Expr::Bin(BinOp::Add, ValTy::I32, l(size), i32c(TASK_HEAD)),
            );
            let has = waits::has_part(b, rec);
            b.if_(l(has), |b| {
                let part = waits::part_size(b, rec);
                b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(part)));
            });
            each_frame(b, rec, |b, e| {
                let len = b.load(MemTy::I32, l(e), 20);
                let more = b.bin32(BinOp::Add, l(len), i32c(FRAME_HEAD));
                b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(more)));
            });
        });
    });
    let buf = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    let off = b.bin32(BinOp::Mul, l(unit), i32c(8));
    let slot = b.bin32(BinOp::Add, Operand::Global(p.counts), l(off));
    let count = b.load(MemTy::I64, l(slot), 0);
    let count = b.un(UnOp::Wrap, ValTy::I64, l(count));
    b.store(MemTy::I32, l(buf), 0, l(count));
    b.store(MemTy::I32, l(buf), 4, l(tasks));
    let q = b.bin32(BinOp::Add, l(buf), i32c(8));
    p.each_kept(&mut b, |b, rec, _| {
        let its = b.load(MemTy::I32, l(rec), UNIT);
        let mine = b.bin32(BinOp::Eq, l(its), l(unit));
        b.if_(l(mine), |b| {
            let id = b.load(MemTy::I64, l(rec), ID);
            b.store(MemTy::I64, l(q), 0, l(id));
            let at = b.load(MemTy::I64, l(rec), AT);
            b.store(MemTy::I64, l(q), 8, l(at));
            for (field, byte) in [(EVERY, 16), (CANCELLED, 17), (FRESH, 18)] {
                let v = b.load(MemTy::I32, l(rec), field);
                b.store(MemTy::U8, l(q), byte, l(v));
            }
            let has = waits::has_part(b, rec);
            b.store(MemTy::U8, l(q), 19, l(has));
            let n = b.load(MemTy::I32, l(rec), COUNT);
            b.store(MemTy::I32, l(q), 20, l(n));
            let seq = b.load(MemTy::I64, l(rec), SEQ);
            b.store(MemTy::I64, l(q), 24, l(seq));
            b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(TASK_HEAD)));
            b.if_(l(has), |b| waits::encode_part(b, rec, q));
            each_frame(b, rec, |b, e| {
                let f = b.load(MemTy::I32, l(e), 0);
                b.store(MemTy::I32, l(q), 0, l(f));
                let site = b.load(MemTy::I32, l(e), 4);
                b.store(MemTy::I32, l(q), 4, l(site));
                let layout = b.load(MemTy::I64, l(e), 8);
                b.store(MemTy::I64, l(q), 8, l(layout));
                let ptr = b.load(MemTy::I32, l(e), 16);
                let len = b.load(MemTy::I32, l(e), 20);
                b.store(MemTy::I32, l(q), 16, l(len));
                let at = b.bin32(BinOp::Add, l(q), i32c(FRAME_HEAD));
                b.emit(Inst::Copy {
                    dst: l(at),
                    src: l(ptr),
                    len: l(len),
                });
                let next = b.bin32(BinOp::Add, l(at), l(len));
                b.assign(q, Expr::Op(l(next)));
            });
        });
    });
    b.ret(vec![l(buf), l(size)]);
    b.finish()
}

/// Each frame of the task at `rec`: `body` given the frame's entry (function, site,
/// layout, locals, length: [`FRAME`] bytes).
fn each_frame(
    b: &mut FnBuilder,
    rec: patina_ir::Local,
    mut body: impl FnMut(&mut FnBuilder, patina_ir::Local),
) {
    let frames = b.load(MemTy::I32, l(rec), FRAMES);
    let n = b.load(MemTy::I32, l(rec), COUNT);
    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(k), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let off = b.bin32(BinOp::Mul, l(k), i32c(FRAME));
        let e = b.bin32(BinOp::Add, l(frames), l(off));
        body(b, e);
        b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
        b.emit(Inst::Br(0));
    });
}
