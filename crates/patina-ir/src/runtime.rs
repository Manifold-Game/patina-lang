//! The language runtime, as PIR functions generated into every module
//! (docs/compiler-architecture.md, "Memory and the runtime library").
//!
//! Memory is scratch: every export call starts with an empty heap ([`RESET`]) and
//! allocates forward ([`ALLOC`]); nothing in linear memory outlives a call. The
//! canonical ABI's `cabi_realloc` is the same allocator.

use crate::{
    BinOp, Callee, Expr, Function, HEAP, HEAP_BASE, Inst, Local, MemTy, Operand, UnOp, ValTy,
};

pub const ALLOC: &str = "patina.rt.alloc";
pub const RESET: &str = "patina.rt.reset";
pub const REALLOC: &str = "cabi_realloc";
pub const STR_EQ: &str = "patina.rt.str_eq";

/// Every runtime function.
pub fn functions() -> Vec<Function> {
    vec![alloc(), reset(), realloc(), str_eq()]
}

fn l(i: u32) -> Operand {
    Operand::Local(Local(i))
}

/// `alloc(size, align) -> ptr`: bump the heap, growing memory when it runs out.
fn alloc() -> Function {
    let mut f = Function::new(ALLOC, vec![ValTy::I32, ValTy::I32], vec![ValTy::I32]);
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
            callee: Callee::Func(ALLOC.into()),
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

/// `str_eq(p1, l1, p2, l2) -> bool`.
fn str_eq() -> Function {
    let mut f = Function::new(
        STR_EQ,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let i = f.local(ValTy::I32);
    let t = f.local(ValTy::I32);
    let a = f.local(ValTy::I32);
    let b = f.local(ValTy::I32);
    f.body = vec![
        Inst::Set(t, Expr::Bin(BinOp::Ne, ValTy::I32, l(1), l(3))),
        Inst::If {
            cond: Operand::Local(t),
            then: vec![Inst::Return(vec![Operand::I32(0)])],
            otherwise: vec![],
        },
        Inst::Set(i, Expr::Op(Operand::I32(0))),
        Inst::Block(vec![Inst::Loop(vec![
            Inst::Set(
                t,
                Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(i), l(1)),
            ),
            Inst::BrIf(Operand::Local(t), 1),
            Inst::Set(
                a,
                Expr::Bin(BinOp::Add, ValTy::I32, l(0), Operand::Local(i)),
            ),
            Inst::Set(
                a,
                Expr::Load {
                    ty: MemTy::U8,
                    addr: Operand::Local(a),
                    offset: 0,
                },
            ),
            Inst::Set(
                b,
                Expr::Bin(BinOp::Add, ValTy::I32, l(2), Operand::Local(i)),
            ),
            Inst::Set(
                b,
                Expr::Load {
                    ty: MemTy::U8,
                    addr: Operand::Local(b),
                    offset: 0,
                },
            ),
            Inst::Set(
                t,
                Expr::Bin(BinOp::Ne, ValTy::I32, Operand::Local(a), Operand::Local(b)),
            ),
            Inst::If {
                cond: Operand::Local(t),
                then: vec![Inst::Return(vec![Operand::I32(0)])],
                otherwise: vec![],
            },
            Inst::Set(
                i,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(i), Operand::I32(1)),
            ),
            Inst::Br(0),
        ])]),
        Inst::Return(vec![Operand::I32(1)]),
    ];
    let _ = UnOp::Eqz;
    f
}
