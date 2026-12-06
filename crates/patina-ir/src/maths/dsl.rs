//! A float worked out from locals and constants, written with `+`, `-`, `*` and `/`
//! as libm writes it, so a port reads line for line against its source: each
//! operator is one IEEE operation, worked out in the order written (Rust's: left to
//! right, `*` and `/` before `+` and `-`), and nothing is reassociated or fused.

use std::ops::{Add, Div, Mul, Neg, Sub};

use crate::build::{FnBuilder, i32c, i64c, l};
use crate::{BinOp, Expr, Local, Operand, UnOp, ValTy};

/// An `f64` expression, emitted by [`f`].
#[derive(Clone, Debug)]
pub(super) enum F {
    Local(Local),
    Const(f64),
    Bin(BinOp, Box<F>, Box<F>),
    Neg(Box<F>),
}

/// An `f64` local, written into expressions as itself.
#[derive(Clone, Copy, Debug)]
pub(super) struct V(pub Local);

impl From<V> for F {
    fn from(v: V) -> F {
        F::Local(v.0)
    }
}

impl From<f64> for F {
    fn from(x: f64) -> F {
        F::Const(x)
    }
}

macro_rules! ops {
    ($($tr:ident $m:ident $op:ident),*) => {$(
        impl<T: Into<F>> $tr<T> for F {
            type Output = F;
            fn $m(self, r: T) -> F {
                F::Bin(BinOp::$op, Box::new(self), Box::new(r.into()))
            }
        }
        impl<T: Into<F>> $tr<T> for V {
            type Output = F;
            fn $m(self, r: T) -> F {
                F::Bin(BinOp::$op, Box::new(self.into()), Box::new(r.into()))
            }
        }
        impl $tr<F> for f64 {
            type Output = F;
            fn $m(self, r: F) -> F {
                F::Bin(BinOp::$op, Box::new(F::Const(self)), Box::new(r))
            }
        }
        impl $tr<V> for f64 {
            type Output = F;
            fn $m(self, r: V) -> F {
                F::Bin(BinOp::$op, Box::new(F::Const(self)), Box::new(r.into()))
            }
        }
    )*};
}

// On floats `DivS` is `f64.div`.
ops!(Add add Add, Sub sub Sub, Mul mul Mul, Div div DivS);

impl Neg for F {
    type Output = F;
    fn neg(self) -> F {
        F::Neg(Box::new(self))
    }
}

impl Neg for V {
    type Output = F;
    fn neg(self) -> F {
        F::Neg(Box::new(self.into()))
    }
}

/// `e` as an operand: a local or a constant as it is, anything else worked out.
pub(super) fn op(b: &mut FnBuilder, e: F) -> Operand {
    match e {
        F::Local(x) => l(x),
        F::Const(c) => Operand::F64(c.to_bits()),
        F::Bin(o, x, y) => {
            let x = op(b, *x);
            let y = op(b, *y);
            l(b.set(ValTy::F64, Expr::Bin(o, ValTy::F64, x, y)))
        }
        F::Neg(x) => {
            let x = op(b, *x);
            l(b.set(ValTy::F64, Expr::Un(UnOp::FNeg, ValTy::F64, x)))
        }
    }
}

/// `e` worked out into a new local.
pub(super) fn f(b: &mut FnBuilder, e: impl Into<F>) -> V {
    let e = e.into();
    if let F::Bin(..) | F::Neg(_) = e {
        let Operand::Local(x) = op(b, e) else {
            unreachable!("an operation gives a local")
        };
        return V(x);
    }
    let x = op(b, e);
    V(b.set(ValTy::F64, Expr::Op(x)))
}

/// A local to assign later ([`set`]).
pub(super) fn var(b: &mut FnBuilder, e: impl Into<F>) -> V {
    let x = op(b, e.into());
    V(b.set(ValTy::F64, Expr::Op(x)))
}

/// `to = e`.
pub(super) fn set(b: &mut FnBuilder, to: V, e: impl Into<F>) {
    let x = op(b, e.into());
    b.assign(to.0, Expr::Op(x));
}

/// Return `e`.
pub(super) fn ret(b: &mut FnBuilder, e: impl Into<F>) {
    let x = op(b, e.into());
    b.ret(vec![x]);
}

/// `a < c`, `a > c`, … of two floats, as an `i32`.
pub(super) fn cmp(b: &mut FnBuilder, o: BinOp, a: impl Into<F>, c: impl Into<F>) -> Local {
    let a = op(b, a.into());
    let c = op(b, c.into());
    b.set(ValTy::I32, Expr::Bin(o, ValTy::F64, a, c))
}

/// Whether `x` is NaN (`x != x`).
pub(super) fn is_nan(b: &mut FnBuilder, x: V) -> Local {
    cmp(b, BinOp::Ne, x, x)
}

/// `x.to_bits()`.
pub(super) fn bits(b: &mut FnBuilder, x: V) -> Local {
    b.un(UnOp::F64Bits, ValTy::F64, l(x.0))
}

/// `f64::from_bits(u)`.
pub(super) fn from_bits(b: &mut FnBuilder, u: Operand) -> V {
    V(b.un(UnOp::F64FromBits, ValTy::I64, u))
}

/// libm's `get_high_word`: `(x.to_bits() >> 32) as u32`, its bits in an `i32`.
pub(super) fn hi(b: &mut FnBuilder, x: V) -> Local {
    let u = bits(b, x);
    let top = b.bin64(BinOp::ShrU, l(u), i64c(32));
    b.un(UnOp::Wrap, ValTy::I64, l(top))
}

/// libm's `get_low_word`: `x.to_bits() as u32`, its bits in an `i32`.
pub(super) fn lo(b: &mut FnBuilder, x: V) -> Local {
    let u = bits(b, x);
    b.un(UnOp::Wrap, ValTy::I64, l(u))
}

/// libm's `with_set_low_word(x, 0)`: `x` with its low 32 bits cleared.
pub(super) fn low_zero(b: &mut FnBuilder, x: V) -> V {
    let u = bits(b, x);
    let top = b.bin64(BinOp::And, l(u), i64c(0xFFFF_FFFF_0000_0000_u64 as i64));
    from_bits(b, l(top))
}

/// libm's `with_set_high_word(x, h)`: `x` with its high 32 bits `h`'s.
pub(super) fn with_hi(b: &mut FnBuilder, x: V, h: Operand) -> V {
    let u = bits(b, x);
    let low = b.bin64(BinOp::And, l(u), i64c(0xFFFF_FFFF));
    let h = b.un(UnOp::ExtendU, ValTy::I32, h);
    let h = b.bin64(BinOp::Shl, l(h), i64c(32));
    let u = b.bin64(BinOp::Or, l(low), l(h));
    from_bits(b, l(u))
}

/// libm's `with_set_high_word(0.0, h)`.
pub(super) fn from_hi(b: &mut FnBuilder, h: Operand) -> V {
    let h = b.un(UnOp::ExtendU, ValTy::I32, h);
    let h = b.bin64(BinOp::Shl, l(h), i64c(32));
    from_bits(b, l(h))
}

/// `k as f64` of an `i32` (exact).
pub(super) fn of_int(b: &mut FnBuilder, k: Operand) -> V {
    let k = b.un(UnOp::ExtendS, ValTy::I32, k);
    V(b.un(UnOp::I64ToF64, ValTy::I64, l(k)))
}

/// `x as i32` of a float well inside the `i32`s: toward zero.
pub(super) fn to_int(b: &mut FnBuilder, x: impl Into<F>) -> Local {
    let x = op(b, x.into());
    let k = b.un(UnOp::F64ToI64, ValTy::F64, x);
    b.un(UnOp::Wrap, ValTy::I64, l(k))
}

/// `|x|`.
pub(super) fn abs(b: &mut FnBuilder, x: impl Into<F>) -> V {
    let x = op(b, x.into());
    V(b.un(UnOp::FAbs, ValTy::F64, x))
}

/// `sqrt(x)`, correctly rounded on every host, as libm's is.
pub(super) fn sqrt(b: &mut FnBuilder, x: impl Into<F>) -> V {
    let x = op(b, x.into());
    V(b.un(UnOp::FSqrt, ValTy::F64, x))
}

/// `a op c` of two `i32`s.
pub(super) fn i(b: &mut FnBuilder, o: BinOp, a: impl IntoI, c: impl IntoI) -> Local {
    let (a, c) = (a.int(), c.int());
    b.bin32(o, a, c)
}

/// An `i32` operand: a local or a constant.
pub(super) trait IntoI {
    fn int(self) -> Operand;
}

impl IntoI for Local {
    fn int(self) -> Operand {
        l(self)
    }
}

impl IntoI for i32 {
    fn int(self) -> Operand {
        i32c(self)
    }
}

impl IntoI for u32 {
    fn int(self) -> Operand {
        i32c(self as i32)
    }
}
