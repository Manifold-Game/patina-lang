//! The language runtime, as PIR functions generated into every module
//! (docs/compiler-architecture.md, "Memory and the runtime library").
//!
//! Memory is scratch: every export call starts with an empty heap ([`RESET`]) and
//! allocates forward ([`ALLOC`]); nothing in linear memory outlives a call. The
//! canonical ABI's `cabi_realloc` is the same allocator.

use crate::build::FnBuilder;
use crate::{
    BinOp, Callee, Expr, Function, GlobalId, HEAP, HEAP_BASE, Inst, Local, MemTy, Operand, UnOp,
    ValTy,
};

pub const ALLOC: &str = "patina.rt.alloc";
/// [`ALLOC`] for `cabi_realloc` alone: the host calls it while it hands the run a
/// value, when the run can't call the host back to say why it failed, so it only
/// traps. A backend makes [`ALLOC`] say why.
pub const ALLOC_BARE: &str = "patina.rt.alloc_bare";
pub const RESET: &str = "patina.rt.reset";
pub const REALLOC: &str = "cabi_realloc";
pub const STR_EQ: &str = "patina.rt.str_eq";
pub const INT_TO_STR: &str = "patina.rt.int_to_str";

/// Every runtime function.
pub fn functions() -> Vec<Function> {
    vec![
        alloc(ALLOC),
        alloc(ALLOC_BARE),
        reset(),
        realloc(),
        str_eq(),
        int_to_str(),
    ]
}

fn l(i: u32) -> Operand {
    Operand::Local(Local(i))
}

/// `alloc(size, align) -> ptr`: bump the heap, growing memory when it runs out.
/// Two copies, [`ALLOC`] and [`ALLOC_BARE`]: a call between them would cost every
/// allocation.
fn alloc(name: &str) -> Function {
    let mut f = Function::new(name, vec![ValTy::I32, ValTy::I32], vec![ValTy::I32]);
    let p = f.local(ValTy::I32);
    let end = f.local(ValTy::I32);
    let have = f.local(ValTy::I32);
    let need = f.local(ValTy::I32);
    let mask = f.local(ValTy::I32);
    let grown = f.local(ValTy::I32);
    f.body = vec![
        // p = (heap + align - 1) & !(align - 1)
        Inst::Set(
            mask,
            Expr::Bin(BinOp::Sub, ValTy::I32, l(1), Operand::I32(1)),
        ),
        Inst::Set(
            p,
            Expr::Bin(
                BinOp::Add,
                ValTy::I32,
                Operand::Global(HEAP),
                Operand::Local(mask),
            ),
        ),
        Inst::Set(
            mask,
            Expr::Bin(
                BinOp::Xor,
                ValTy::I32,
                Operand::Local(mask),
                Operand::I32(-1),
            ),
        ),
        Inst::Set(
            p,
            Expr::Bin(
                BinOp::And,
                ValTy::I32,
                Operand::Local(p),
                Operand::Local(mask),
            ),
        ),
        Inst::Set(
            end,
            Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), l(0)),
        ),
        // Grow when the end is past the memory.
        Inst::Set(have, Expr::MemorySize),
        Inst::Set(
            have,
            Expr::Bin(
                BinOp::Shl,
                ValTy::I32,
                Operand::Local(have),
                Operand::I32(16),
            ),
        ),
        Inst::Set(
            need,
            Expr::Bin(
                BinOp::GtS,
                ValTy::I32,
                Operand::Local(end),
                Operand::Local(have),
            ),
        ),
        Inst::If {
            cond: Operand::Local(need),
            then: vec![
                Inst::Set(
                    need,
                    Expr::Bin(
                        BinOp::Sub,
                        ValTy::I32,
                        Operand::Local(end),
                        Operand::Local(have),
                    ),
                ),
                Inst::Set(
                    need,
                    Expr::Bin(
                        BinOp::Add,
                        ValTy::I32,
                        Operand::Local(need),
                        Operand::I32(0xffff),
                    ),
                ),
                Inst::Set(
                    need,
                    Expr::Bin(
                        BinOp::ShrU,
                        ValTy::I32,
                        Operand::Local(need),
                        Operand::I32(16),
                    ),
                ),
                Inst::Set(grown, Expr::MemoryGrow(Operand::Local(need))),
                Inst::Set(
                    grown,
                    Expr::Bin(
                        BinOp::Eq,
                        ValTy::I32,
                        Operand::Local(grown),
                        Operand::I32(-1),
                    ),
                ),
                Inst::If {
                    cond: Operand::Local(grown),
                    then: vec![Inst::Trap],
                    otherwise: vec![],
                },
            ],
            otherwise: vec![],
        },
        Inst::SetGlobal(HEAP, Operand::Local(end)),
        Inst::Return(vec![Operand::Local(p)]),
    ];
    f
}

/// The heap of a module that keeps memory between calls (criterion 4's C06): one
/// region of it, `[lo, hi)`, holds what the module keeps (a kind of data's decoded
/// entries, while its revision holds), and every call's heap goes around it. The
/// allocator bumps up to `limit`, the end of the free range it is in (the kept
/// region's start, or memory's end), and an allocation that would cross into the
/// kept region starts past it. No region is `lo == hi == 0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    pub limit: GlobalId,
    pub lo: GlobalId,
    pub hi: GlobalId,
}

/// [`ALLOC`], [`ALLOC_BARE`] and [`RESET`] for a module that keeps memory
/// ([`Kept`]), in place of [`functions`]' (they compare the end with a global where
/// those read the memory's size).
pub fn kept_functions(k: Kept) -> Vec<Function> {
    vec![
        kept_alloc(ALLOC, k),
        kept_alloc(ALLOC_BARE, k),
        kept_reset(k),
    ]
}

/// The memory's size in bytes.
fn memory_end(b: &mut FnBuilder) -> Local {
    let pages = b.set(ValTy::I32, Expr::MemorySize);
    b.bin32(BinOp::Shl, crate::build::l(pages), crate::build::i32c(16))
}

fn kept_alloc(name: &str, k: Kept) -> Function {
    use crate::build::{i32c, l};
    let g = Operand::Global;
    let mut b = FnBuilder::new(name, vec![ValTy::I32, ValTy::I32], vec![ValTy::I32]);
    let (size, align) = (b.param(0), b.param(1));
    let mask = b.bin32(BinOp::Sub, l(align), i32c(1));
    let not = b.bin32(BinOp::Xor, l(mask), i32c(-1));
    let up = b.bin32(BinOp::Add, g(HEAP), l(mask));
    let p = b.bin32(BinOp::And, l(up), l(not));
    let end = b.bin32(BinOp::Add, l(p), l(size));
    let over = b.bin32(BinOp::GtS, l(end), g(k.limit));
    b.if_(l(over), |b| {
        // Below the kept region (or where it starts): start past it.
        let below = b.bin32(BinOp::LtU, l(p), g(k.hi));
        b.if_(l(below), |b| {
            let up = b.bin32(BinOp::Add, g(k.hi), l(mask));
            b.assign(p, Expr::Bin(BinOp::And, ValTy::I32, l(up), l(not)));
            b.assign(end, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(size)));
        });
        // Then up to memory's end, grown when it is short.
        let have = memory_end(b);
        let short = b.bin32(BinOp::GtS, l(end), l(have));
        b.if_(l(short), |b| {
            let need = b.bin32(BinOp::Sub, l(end), l(have));
            let need = b.bin32(BinOp::Add, l(need), i32c(0xffff));
            let need = b.bin32(BinOp::ShrU, l(need), i32c(16));
            let grown = b.set(ValTy::I32, Expr::MemoryGrow(l(need)));
            let failed = b.bin32(BinOp::Eq, l(grown), i32c(-1));
            b.if_(l(failed), |b| b.emit(Inst::Trap));
            let now = memory_end(b);
            b.assign(have, Expr::Op(l(now)));
        });
        b.emit(Inst::SetGlobal(k.limit, l(have)));
    });
    b.emit(Inst::SetGlobal(HEAP, l(end)));
    b.ret(vec![l(p)]);
    b.finish()
}

/// [`RESET`] for a module that keeps memory: the heap starts again at its base, its
/// free range ending where the kept region starts (or at memory's end).
fn kept_reset(k: Kept) -> Function {
    use crate::build::{i32c, l};
    let mut b = FnBuilder::new(RESET, vec![], vec![]);
    b.emit(Inst::SetGlobal(HEAP, Operand::Global(HEAP_BASE)));
    let end = memory_end(&mut b);
    let some = b.bin32(BinOp::Ne, Operand::Global(k.lo), i32c(0));
    b.if_(l(some), |b| b.assign(end, Expr::Op(Operand::Global(k.lo))));
    b.emit(Inst::SetGlobal(k.limit, l(end)));
    b.ret(vec![]);
    b.finish()
}

/// `reset()`: drop everything the last call allocated.
fn reset() -> Function {
    let mut f = Function::new(RESET, vec![], vec![]);
    f.body = vec![Inst::SetGlobal(HEAP, Operand::Global(HEAP_BASE))];
    f
}

/// The canonical ABI's `cabi_realloc(old, old_size, align, new_size) -> ptr`.
fn realloc() -> Function {
    let mut f = Function::new(
        REALLOC,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let p = f.local(ValTy::I32);
    let fits = f.local(ValTy::I32);
    let has_old = f.local(ValTy::I32);
    f.body = vec![
        Inst::Set(
            has_old,
            Expr::Bin(BinOp::Ne, ValTy::I32, l(0), Operand::I32(0)),
        ),
        Inst::Set(fits, Expr::Bin(BinOp::LeS, ValTy::I32, l(3), l(1))),
        Inst::Set(
            fits,
            Expr::Bin(
                BinOp::And,
                ValTy::I32,
                Operand::Local(fits),
                Operand::Local(has_old),
            ),
        ),
        Inst::If {
            cond: Operand::Local(fits),
            then: vec![Inst::Return(vec![l(0)])],
            otherwise: vec![],
        },
        Inst::Call {
            callee: Callee::Func(ALLOC_BARE.into()),
            args: vec![l(3), l(2)],
            results: vec![p],
        },
        Inst::If {
            cond: Operand::Local(has_old),
            then: vec![Inst::Copy {
                dst: Operand::Local(p),
                src: l(0),
                len: l(1),
            }],
            otherwise: vec![],
        },
        Inst::Return(vec![Operand::Local(p)]),
    ];
    f
}

/// `str_eq(p1, l1, p2, l2) -> bool`: eight bytes at a time, then four, then the last
/// three at most one by one (criterion 4's C04: a part's write-back compares its
/// whole bytes with what the run started from, which byte by byte was most of a
/// large map's run that reads one key; and most texts compared are short).
fn str_eq() -> Function {
    use crate::build::{i32c, l};
    let mut b = FnBuilder::new(STR_EQ, vec![ValTy::I32; 4], vec![ValTy::I32]);
    let (p, n, q, m) = (b.param(0), b.param(1), b.param(2), b.param(3));
    let differ = b.bin32(BinOp::Ne, l(n), l(m));
    b.if_(l(differ), |b| b.ret(vec![i32c(0)]));
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let words = b.bin32(BinOp::And, l(n), i32c(-8));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(words));
        b.emit(Inst::BrIf(l(done), 1));
        let at = b.bin32(BinOp::Add, l(p), l(i));
        let x = b.load(MemTy::I64, l(at), 0);
        let at = b.bin32(BinOp::Add, l(q), l(i));
        let y = b.load(MemTy::I64, l(at), 0);
        let ne = b.bin64(BinOp::Ne, l(x), l(y));
        b.if_(l(ne), |b| b.ret(vec![i32c(0)]));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(8)));
        b.emit(Inst::Br(0));
    });
    // Four bytes, when as many are left: what is left then is at most three.
    let four = b.bin32(BinOp::And, l(n), i32c(4));
    b.if_(l(four), |b| {
        let at = b.bin32(BinOp::Add, l(p), l(i));
        let x = b.load(MemTy::I32, l(at), 0);
        let at = b.bin32(BinOp::Add, l(q), l(i));
        let y = b.load(MemTy::I32, l(at), 0);
        let ne = b.bin32(BinOp::Ne, l(x), l(y));
        b.if_(l(ne), |b| b.ret(vec![i32c(0)]));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(4)));
    });
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let at = b.bin32(BinOp::Add, l(p), l(i));
        let x = b.load(MemTy::U8, l(at), 0);
        let at = b.bin32(BinOp::Add, l(q), l(i));
        let y = b.load(MemTy::U8, l(at), 0);
        let ne = b.bin32(BinOp::Ne, l(x), l(y));
        b.if_(l(ne), |b| b.ret(vec![i32c(0)]));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    b.ret(vec![i32c(1)]);
    b.finish()
}

/// `int_to_str(n) -> (ptr, len)`: an int in decimal, `-` first when negative.
fn int_to_str() -> Function {
    use crate::build::{FnBuilder, i32c, i64c, l as bl};
    let mut b = FnBuilder::new(INT_TO_STR, vec![ValTy::I64], vec![ValTy::I32, ValTy::I32]);
    let n = b.param(0);
    // 20 digits and a sign, written from the end.
    let buf = b.call_fn(ALLOC, vec![i32c(24), i32c(1)], &[ValTy::I32])[0];
    let end = b.bin32(BinOp::Add, bl(buf), i32c(24));
    let p = b.set(ValTy::I32, Expr::Op(bl(end)));
    let neg = b.bin64(BinOp::LtS, bl(n), i64c(0));
    // Work on the negative, so the smallest int has room.
    let v = b.set(ValTy::I64, Expr::Op(bl(n)));
    b.if_(bl(neg), |_| {});
    let pos = b.un(UnOp::Eqz, ValTy::I32, bl(neg));
    b.if_(bl(pos), |b| {
        b.assign(v, Expr::Bin(BinOp::Sub, ValTy::I64, i64c(0), bl(v)));
    });
    b.loop_(|b| {
        let q = b.bin64(BinOp::DivS, bl(v), i64c(10));
        let r = b.bin64(BinOp::RemS, bl(v), i64c(10));
        // r is in -9..=0.
        let d = b.bin64(BinOp::Sub, i64c(48), bl(r));
        let d32 = b.un(UnOp::Wrap, ValTy::I64, bl(d));
        b.assign(p, Expr::Bin(BinOp::Sub, ValTy::I32, bl(p), i32c(1)));
        b.store(MemTy::U8, bl(p), 0, bl(d32));
        b.assign(v, Expr::Op(bl(q)));
        let more = b.bin64(BinOp::Ne, bl(v), i64c(0));
        b.emit(Inst::BrIf(bl(more), 0));
        b.emit(Inst::Br(1));
    });
    b.if_(bl(neg), |b| {
        b.assign(p, Expr::Bin(BinOp::Sub, ValTy::I32, bl(p), i32c(1)));
        b.store(MemTy::U8, bl(p), 0, i32c(45));
    });
    let len = b.bin32(BinOp::Sub, bl(end), bl(p));
    b.ret(vec![bl(p), bl(len)]);
    b.finish()
}
