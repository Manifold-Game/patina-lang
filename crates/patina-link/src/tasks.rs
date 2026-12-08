//! The task runtime a resumable function calls (`patina_ir::lower::task_rt`), over
//! a state block in the call's heap. A backend's task system fills the block when
//! a paused task resumes (its frames, its wake, the clock) and reads it back when
//! the run ends: the frames pushed by calls that paused again and the wake they
//! set. Where tasks are kept between runs, and how they are woken, is the
//! backend's; what the runtime does with them is here.
//!
//! The state block, at the address [`TaskRuntime::state`] holds:
//!
//! | Offset | Value |
//! |---|---|
//! | 0 | the frames being resumed: an array of [`FRAME`]-byte frames (function, site, layout, locals pointer, length) |
//! | 4 | how many |
//! | 8 | the next to resume |
//! | 12 | the frames pushed by pausing calls, innermost first, the same shape |
//! | 16 | how many |
//! | 20 | the task is being cancelled |
//! | 24 | the wake waits every tick |
//! | 32 | the wake's tick, -1 for none |
//! | 40 | the world's tick |
//! | 48 | ticks a second |
//!
//! It is [`STATE_SIZE`] bytes. Code that pauses woken by a change
//! ([`TaskRuntime::watches`]) has 16 more bytes for each of up to [`MAX_WATCHES`]
//! watches (what changed: two `i64`s the backend gives meaning) from
//! [`WATCHES_AT`], and their count at [`WATCH_COUNT`]. A wake set drops them.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::task_rt;
use patina_ir::{
    BinOp, Expr, Function, GlobalId, Inst, Local, MemTy, Module, Operand, UnOp, ValTy,
};

/// How many bytes the state block takes, with no watches.
pub const STATE_SIZE: i32 = 56;
/// Where a mod that watches keeps how many watches the wake being built has.
pub const WATCH_COUNT: u32 = 28;
/// Where its watches are, 16 bytes each.
pub const WATCHES_AT: i32 = 56;
/// The most a wake watches; past them, it comes every tick.
pub const MAX_WATCHES: i32 = 16;
/// How many bytes a frame takes: function, site, layout, locals pointer, length.
pub const FRAME: i32 = 24;
/// The most frames a paused call's stack holds ([`task_rt::MAX_FRAMES`]).
pub const MAX_FRAMES: i32 = task_rt::MAX_FRAMES;

/// How the task runtime is made for a mod.
#[derive(Clone, Copy, Debug)]
pub struct TaskRuntime<'a> {
    /// The global holding the state block's address while a task runs.
    pub state: GlobalId,
    /// A global that holds a frame of the backend's own while it is nonzero, which
    /// counts against [`MAX_FRAMES`] (Manifold's frame of the player whose run
    /// started a call); none when the backend keeps none.
    pub held: Option<GlobalId>,
    /// What a run is told when its calls that wait are nested past the most.
    pub too_deep: &'a [u8],
    /// Code pauses woken by a change ([`task_rt::WATCH`]).
    pub watches: bool,
    /// Where the state block keeps how many events a wake waits for, in a mod that
    /// waits for events: a wake with any comes every tick.
    pub events_at: Option<u32>,
}

fn st(b: &mut FnBuilder, g: GlobalId) -> Local {
    b.set(ValTy::I32, Expr::Op(Operand::Global(g)))
}

/// The task runtime: the functions a resumable function calls.
pub fn task_runtime(m: &mut Module, rt: &TaskRuntime<'_>) -> Vec<Function> {
    let mut out = Vec::new();

    // next_frame() -> (site, locals)
    let mut b = FnBuilder::new(task_rt::NEXT_FRAME, vec![], vec![ValTy::I32, ValTy::I32]);
    let s = st(&mut b, rt.state);
    let depth = b.load(MemTy::I32, l(s), 8);
    let n = b.load(MemTy::I32, l(s), 4);
    let past = b.bin32(BinOp::GeS, l(depth), l(n));
    b.if_(l(past), |b| b.ret(vec![i32c(0), i32c(0)]));
    let base = b.load(MemTy::I32, l(s), 0);
    let off = b.bin32(BinOp::Mul, l(depth), i32c(FRAME));
    let e = b.bin32(BinOp::Add, l(base), l(off));
    let next = b.bin32(BinOp::Add, l(depth), i32c(1));
    b.store(MemTy::I32, l(s), 8, l(next));
    let site = b.load(MemTy::I32, l(e), 4);
    let ptr = b.load(MemTy::I32, l(e), 16);
    b.ret(vec![l(site), l(ptr)]);
    out.push(b.finish());

    // push_frame(function, site, layout, ptr, len)
    let mut b = FnBuilder::new(
        task_rt::PUSH_FRAME,
        vec![ValTy::I32, ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
        vec![],
    );
    let s = st(&mut b, rt.state);
    let n = b.load(MemTy::I32, l(s), 16);
    // A frame the backend holds (Manifold's run's player's) is one of the 32 [B6].
    let held = match rt.held {
        Some(g) => {
            let rec = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
            let has = b.bin32(BinOp::Ne, l(rec), i32c(0));
            b.bin32(BinOp::Add, l(n), l(has))
        }
        None => n,
    };
    let full = b.bin32(BinOp::GeS, l(held), i32c(MAX_FRAMES));
    let (why, wlen) = (m.data(rt.too_deep.to_vec()), rt.too_deep.len() as i32);
    b.if_(l(full), |b| {
        b.call_fn(
            crate::entries::FAIL_HERE,
            vec![Operand::Data(why), i32c(wlen)],
            &[],
        );
    });
    let base = b.load(MemTy::I32, l(s), 12);
    let off = b.bin32(BinOp::Mul, l(n), i32c(FRAME));
    let e = b.bin32(BinOp::Add, l(base), l(off));
    b.store(MemTy::I32, l(e), 0, l(b.param(0)));
    b.store(MemTy::I32, l(e), 4, l(b.param(1)));
    b.store(MemTy::I64, l(e), 8, l(b.param(2)));
    b.store(MemTy::I32, l(e), 16, l(b.param(3)));
    b.store(MemTy::I32, l(e), 20, l(b.param(4)));
    let n1 = b.bin32(BinOp::Add, l(n), i32c(1));
    b.store(MemTy::I32, l(s), 16, l(n1));
    b.ret(vec![]);
    out.push(b.finish());

    // cancelling() -> i32, set_cancelling(i32)
    let mut b = FnBuilder::new(task_rt::CANCELLING, vec![], vec![ValTy::I32]);
    let s = st(&mut b, rt.state);
    let c = b.load(MemTy::I32, l(s), 20);
    b.ret(vec![l(c)]);
    out.push(b.finish());
    let mut b = FnBuilder::new(task_rt::SET_CANCELLING, vec![ValTy::I32], vec![]);
    let s = st(&mut b, rt.state);
    b.store(MemTy::I32, l(s), 20, l(b.param(0)));
    b.ret(vec![]);
    out.push(b.finish());

    // now() -> i64
    let mut b = FnBuilder::new(task_rt::NOW, vec![], vec![ValTy::I64]);
    let s = st(&mut b, rt.state);
    let t = b.load(MemTy::I64, l(s), 40);
    b.ret(vec![l(t)]);
    out.push(b.finish());

    // ticks(seconds) -> i64: rounded at the world's rate, at least 0.
    let mut b = FnBuilder::new(task_rt::TICKS, vec![ValTy::F64], vec![ValTy::I64]);
    let s = st(&mut b, rt.state);
    let rate = b.load(MemTy::I32, l(s), 48);
    let time = l(b.param(0));
    let t = ticks(&mut b, time, l(rate), Round::Nearest, 0, i64::MAX);
    b.ret(vec![l(t)]);
    out.push(b.finish());

    // wake_get() -> (at, every), wake_set(at, every)
    let mut b = FnBuilder::new(task_rt::WAKE_GET, vec![], vec![ValTy::I64, ValTy::I32]);
    let s = st(&mut b, rt.state);
    let at = b.load(MemTy::I64, l(s), 32);
    let ev = b.load(MemTy::I32, l(s), 24);
    if rt.watches || rt.events_at.is_some() {
        let mut ev = ev;
        if rt.watches {
            // A wake that watches is one that comes every tick to a race that
            // rebuilds its wake over a call: the race sets its own, which drops
            // the call's watches, and polls the call as before [I5].
            let n = b.load(MemTy::I32, l(s), WATCH_COUNT);
            let some = b.bin32(BinOp::Ne, l(n), i32c(0));
            ev = b.bin32(BinOp::Or, l(ev), l(some));
        }
        if let Some(events) = rt.events_at {
            // A wake with events comes every tick to a race that rebuilds its
            // wake over a call: the race resumes the call each pass, and it
            // lists its events again [I4c].
            let n = b.load(MemTy::I32, l(s), events);
            let some = b.bin32(BinOp::Ne, l(n), i32c(0));
            ev = b.bin32(BinOp::Or, l(ev), l(some));
        }
        b.ret(vec![l(at), l(ev)]);
    } else {
        b.ret(vec![l(at), l(ev)]);
    }
    out.push(b.finish());
    let mut b = FnBuilder::new(task_rt::WAKE_SET, vec![ValTy::I64, ValTy::I32], vec![]);
    let s = st(&mut b, rt.state);
    b.store(MemTy::I64, l(s), 32, l(b.param(0)));
    b.store(MemTy::I32, l(s), 24, l(b.param(1)));
    if rt.watches {
        b.store(MemTy::I32, l(s), WATCH_COUNT, i32c(0));
    }
    b.ret(vec![]);
    out.push(b.finish());
    if rt.watches {
        // watch(entity, part): one more watch, or every tick past the most.
        let mut b = FnBuilder::new(task_rt::WATCH, vec![ValTy::I64, ValTy::I64], vec![]);
        let s = st(&mut b, rt.state);
        let n = b.load(MemTy::I32, l(s), WATCH_COUNT);
        let full = b.bin32(BinOp::GeS, l(n), i32c(MAX_WATCHES));
        b.if_(l(full), |b| {
            b.store(MemTy::I32, l(s), 24, i32c(1));
            b.ret(vec![]);
        });
        let off = b.bin32(BinOp::Mul, l(n), i32c(16));
        let off = b.bin32(BinOp::Add, l(off), i32c(WATCHES_AT));
        let e = b.bin32(BinOp::Add, l(s), l(off));
        b.store(MemTy::I64, l(e), 0, l(b.param(0)));
        b.store(MemTy::I64, l(e), 8, l(b.param(1)));
        let n1 = b.bin32(BinOp::Add, l(n), i32c(1));
        b.store(MemTy::I32, l(s), WATCH_COUNT, l(n1));
        b.ret(vec![]);
        out.push(b.finish());
    }

    // keep_inner(): the frames below the cursor, pushed again innermost first.
    let mut b = FnBuilder::new(task_rt::KEEP_INNER, vec![], vec![]);
    let s = st(&mut b, rt.state);
    let depth = b.load(MemTy::I32, l(s), 8);
    let i = b.load(MemTy::I32, l(s), 4);
    let base = b.load(MemTy::I32, l(s), 0);
    b.loop_(|b| {
        b.assign(i, Expr::Bin(BinOp::Sub, ValTy::I32, l(i), i32c(1)));
        let done = b.bin32(BinOp::LtS, l(i), l(depth));
        b.emit(Inst::BrIf(l(done), 1));
        let off = b.bin32(BinOp::Mul, l(i), i32c(FRAME));
        let e = b.bin32(BinOp::Add, l(base), l(off));
        let f = b.load(MemTy::I32, l(e), 0);
        let site = b.load(MemTy::I32, l(e), 4);
        let lay = b.load(MemTy::I64, l(e), 8);
        let p = b.load(MemTy::I32, l(e), 16);
        let n = b.load(MemTy::I32, l(e), 20);
        b.call_fn(
            task_rt::PUSH_FRAME,
            vec![l(f), l(site), l(lay), l(p), l(n)],
            &[],
        );
        b.emit(Inst::Br(0));
    });
    b.ret(vec![]);
    out.push(b.finish());
    out
}

/// What a race of several calls asks of the task runtime [O4]: how many frames
/// were pushed, keeping the next `n` frames to resume, and rewinding the last
/// `n` pushed to be resumed next (before the rest).
pub fn race_runtime(state: GlobalId) -> Vec<Function> {
    let mut out = Vec::new();

    // pushed() -> i32
    let mut b = FnBuilder::new(task_rt::PUSHED, vec![], vec![ValTy::I32]);
    let s = st(&mut b, state);
    let n = b.load(MemTy::I32, l(s), 16);
    b.ret(vec![l(n)]);
    out.push(b.finish());

    // keep_next(n): the next n frames to resume, pushed again innermost first.
    let mut b = FnBuilder::new(task_rt::KEEP_NEXT, vec![ValTy::I32], vec![]);
    let s = st(&mut b, state);
    let depth = b.load(MemTy::I32, l(s), 8);
    let count = b.load(MemTy::I32, l(s), 4);
    let base = b.load(MemTy::I32, l(s), 0);
    let end = b.bin32(BinOp::Add, l(depth), l(b.param(0)));
    let end = b.set(ValTy::I32, Expr::Op(l(end)));
    let over = b.bin32(BinOp::GtS, l(end), l(count));
    b.if_(l(over), |b| b.assign(end, Expr::Op(l(count))));
    let i = b.set(ValTy::I32, Expr::Op(l(end)));
    b.loop_(|b| {
        b.assign(i, Expr::Bin(BinOp::Sub, ValTy::I32, l(i), i32c(1)));
        let done = b.bin32(BinOp::LtS, l(i), l(depth));
        b.emit(Inst::BrIf(l(done), 1));
        let off = b.bin32(BinOp::Mul, l(i), i32c(FRAME));
        let e = b.bin32(BinOp::Add, l(base), l(off));
        let f = b.load(MemTy::I32, l(e), 0);
        let site = b.load(MemTy::I32, l(e), 4);
        let lay = b.load(MemTy::I64, l(e), 8);
        let p = b.load(MemTy::I32, l(e), 16);
        let n = b.load(MemTy::I32, l(e), 20);
        b.call_fn(
            task_rt::PUSH_FRAME,
            vec![l(f), l(site), l(lay), l(p), l(n)],
            &[],
        );
        b.emit(Inst::Br(0));
    });
    b.store(MemTy::I32, l(s), 8, l(end));
    b.ret(vec![]);
    out.push(b.finish());

    // rewind(n): the last n frames pushed (innermost first) are the next to
    // resume (outermost first), before the frames still to resume.
    let mut b = FnBuilder::new(task_rt::REWIND, vec![ValTy::I32], vec![]);
    let s = st(&mut b, state);
    let pushed = b.load(MemTy::I32, l(s), 16);
    let n = b.set(ValTy::I32, Expr::Op(l(b.param(0))));
    let over = b.bin32(BinOp::GtS, l(n), l(pushed));
    b.if_(l(over), |b| b.assign(n, Expr::Op(l(pushed))));
    let depth = b.load(MemTy::I32, l(s), 8);
    let count = b.load(MemTy::I32, l(s), 4);
    let rest = b.bin32(BinOp::Sub, l(count), l(depth));
    let rest = b.set(ValTy::I32, Expr::Op(l(rest)));
    let neg = b.bin32(BinOp::LtS, l(rest), i32c(0));
    b.if_(l(neg), |b| b.assign(rest, Expr::Op(i32c(0))));
    let total = b.bin32(BinOp::Add, l(n), l(rest));
    let bytes = b.bin32(BinOp::Mul, l(total), i32c(FRAME));
    let bytes = b.bin32(BinOp::Add, l(bytes), i32c(8));
    let fresh = b.call_fn(
        patina_ir::runtime::ALLOC,
        vec![l(bytes), i32c(8)],
        &[ValTy::I32],
    )[0];
    let pbase = b.load(MemTy::I32, l(s), 12);
    let base = b.load(MemTy::I32, l(s), 0);
    // The rewound frames, outermost (the last pushed) first.
    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(k), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let from = b.bin32(BinOp::Sub, l(pushed), i32c(1));
        let from = b.bin32(BinOp::Sub, l(from), l(k));
        let off = b.bin32(BinOp::Mul, l(from), i32c(FRAME));
        let src = b.bin32(BinOp::Add, l(pbase), l(off));
        let off = b.bin32(BinOp::Mul, l(k), i32c(FRAME));
        let dst = b.bin32(BinOp::Add, l(fresh), l(off));
        b.emit(Inst::Copy {
            dst: l(dst),
            src: l(src),
            len: i32c(FRAME),
        });
        b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
        b.emit(Inst::Br(0));
    });
    // Then the frames still to resume, as they were.
    let off = b.bin32(BinOp::Mul, l(depth), i32c(FRAME));
    let src = b.bin32(BinOp::Add, l(base), l(off));
    let off = b.bin32(BinOp::Mul, l(n), i32c(FRAME));
    let dst = b.bin32(BinOp::Add, l(fresh), l(off));
    let len = b.bin32(BinOp::Mul, l(rest), i32c(FRAME));
    b.emit(Inst::Copy {
        dst: l(dst),
        src: l(src),
        len: l(len),
    });
    b.store(MemTy::I32, l(s), 0, l(fresh));
    b.store(MemTy::I32, l(s), 4, l(total));
    b.store(MemTy::I32, l(s), 8, i32c(0));
    let left = b.bin32(BinOp::Sub, l(pushed), l(n));
    b.store(MemTy::I32, l(s), 16, l(left));
    b.ret(vec![]);
    out.push(b.finish());
    out
}

/// How a time becomes whole ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Round {
    /// The nearest tick, halves up.
    Nearest,
    /// The first tick at or after the time.
    Up,
}

/// A time in seconds as ticks at `rate` (ticks a second, an `i32`), rounded and
/// kept within `min..=max`: the one place a time is made ticks, so every host
/// call that takes ticks gets a count in the range it takes. A time below `min`
/// ticks is `min`, one past `max` is `max`, and not-a-number is `min`.
pub fn ticks(
    b: &mut FnBuilder,
    seconds: Operand,
    rate: Operand,
    round: Round,
    min: i64,
    max: i64,
) -> Local {
    let r64 = b.un(UnOp::ExtendU, ValTy::I32, rate);
    let rf = b.un(UnOp::I64ToF64, ValTy::I64, l(r64));
    let x = b.set(
        ValTy::F64,
        Expr::Bin(BinOp::Mul, ValTy::F64, seconds, l(rf)),
    );
    let whole = match round {
        Round::Nearest => {
            let half = b.set(
                ValTy::F64,
                Expr::Bin(BinOp::Add, ValTy::F64, l(x), Operand::F64(0.5f64.to_bits())),
            );
            b.un(UnOp::FFloor, ValTy::F64, l(half))
        }
        Round::Up => b.un(UnOp::FCeil, ValTy::F64, l(x)),
    };
    // Saturating, and 0 for not-a-number.
    let t = b.un(UnOp::F64ToI64, ValTy::F64, l(whole));
    let low = b.bin64(BinOp::LtS, l(t), i64c(min));
    b.if_(l(low), |b| b.assign(t, Expr::Op(i64c(min))));
    let high = b.bin64(BinOp::GtS, l(t), i64c(max));
    b.if_(l(high), |b| b.assign(t, Expr::Op(i64c(max))));
    t
}
