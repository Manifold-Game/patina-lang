//! `cos` and `tan`: libm 0.2.16's `cos`, `tan` and `k_tan`, on `sin`'s kernels and
//! reduction ([`super`]).

// The constants are libm's, digit for digit, so a reader can hold them against it.
#![allow(clippy::excessive_precision)]
// libm writes π/4 out as digits, beside its low part.
#![allow(clippy::approx_constant)]

use super::dsl::{V, f, hi, i, of_int, ret, var};
use super::{COS, COS_K, REM_PIO2, SIN_K, TAN, TAN_K, high_word};
use crate::build::{FnBuilder, i32c, l};
use crate::{BinOp, Function, UnOp, ValTy};

/// libm's `cos`.
pub(super) fn cos() -> Function {
    let mut b = FnBuilder::new(COS, vec![ValTy::F64], vec![ValTy::F64]);
    let x = b.param(0);
    let ix = high_word(&mut b, l(x));
    // |x| ~< π/4.
    let small = b.bin32(BinOp::LeS, l(ix), i32c(0x3fe9_21fb));
    b.if_(l(small), |b| {
        // |x| < 2^-27·√2: `x as i32` is 0 there, so 1.
        let tiny = b.bin32(BinOp::LtS, l(ix), i32c(0x3e46_a09e));
        b.if_(l(tiny), |b| ret(b, 1.0));
        let c = b.call_fn(COS_K, vec![l(x), F64_ZERO], &[ValTy::F64]);
        b.ret(vec![l(c[0])]);
    });
    // cos(inf or NaN) is NaN.
    let nan = b.bin32(BinOp::GeS, l(ix), i32c(0x7ff0_0000));
    b.if_(l(nan), |b| ret(b, V(x) - V(x)));
    let r = b.call_fn(REM_PIO2, vec![l(x)], &[ValTy::I32, ValTy::F64, ValTy::F64]);
    let (n, y0, y1) = (r[0], r[1], r[2]);
    let q = b.bin32(BinOp::And, l(n), i32c(3));
    for (case, sine, negate) in [(0, false, false), (1, true, true), (2, false, true)] {
        let is = b.bin32(BinOp::Eq, l(q), i32c(case));
        b.if_(l(is), |b| {
            let v = if sine {
                b.call_fn(SIN_K, vec![l(y0), l(y1), i32c(1)], &[ValTy::F64])[0]
            } else {
                b.call_fn(COS_K, vec![l(y0), l(y1)], &[ValTy::F64])[0]
            };
            if negate {
                ret(b, -V(v));
            } else {
                b.ret(vec![l(v)]);
            }
        });
    }
    let s = b.call_fn(SIN_K, vec![l(y0), l(y1), i32c(1)], &[ValTy::F64]);
    b.ret(vec![l(s[0])]);
    b.finish()
}

const F64_ZERO: crate::Operand = crate::Operand::F64(0);

/// libm's `tan`.
pub(super) fn tan() -> Function {
    let mut b = FnBuilder::new(TAN, vec![ValTy::F64], vec![ValTy::F64]);
    let x = b.param(0);
    let ix = high_word(&mut b, l(x));
    // |x| ~< π/4.
    let small = b.bin32(BinOp::LeS, l(ix), i32c(0x3fe9_21fb));
    b.if_(l(small), |b| {
        // |x| < 2^-27: x itself.
        let tiny = b.bin32(BinOp::LtS, l(ix), i32c(0x3e40_0000));
        b.if_(l(tiny), |b| b.ret(vec![l(x)]));
        let t = b.call_fn(TAN_K, vec![l(x), F64_ZERO, i32c(0)], &[ValTy::F64]);
        b.ret(vec![l(t[0])]);
    });
    // tan(inf or NaN) is NaN.
    let nan = b.bin32(BinOp::GeS, l(ix), i32c(0x7ff0_0000));
    b.if_(l(nan), |b| ret(b, V(x) - V(x)));
    let r = b.call_fn(REM_PIO2, vec![l(x)], &[ValTy::I32, ValTy::F64, ValTy::F64]);
    let odd = b.bin32(BinOp::And, l(r[0]), i32c(1));
    let t = b.call_fn(TAN_K, vec![l(r[1]), l(r[2]), l(odd)], &[ValTy::F64]);
    b.ret(vec![l(t[0])]);
    b.finish()
}

const T: [f64; 13] = [
    3.33333333333334091986e-01,
    1.33333333333201242699e-01,
    5.39682539762260521377e-02,
    2.18694882948595424599e-02,
    8.86323982359930005737e-03,
    3.59207910759131235356e-03,
    1.45620945432529025516e-03,
    5.88041240820264096874e-04,
    2.46463134818469906812e-04,
    7.81794442939557092300e-05,
    7.14072491382608190305e-05,
    -1.85586374855275456654e-05,
    2.59073051863633712884e-05,
];
const PIO4: f64 = 7.85398163397448278999e-01;
const PIO4_LO: f64 = 3.06161699786838301793e-17;

/// libm's `k_tan(x, y, odd)`: the tangent of `x + y` for |x| ≤ π/4, or minus its
/// reciprocal when `odd` is 1.
pub(super) fn k_tan() -> Function {
    let mut b = FnBuilder::new(
        TAN_K,
        vec![ValTy::F64, ValTy::F64, ValTy::I32],
        vec![ValTy::F64],
    );
    let (x0, y0, odd) = (b.param(0), b.param(1), b.param(2));
    let hx = hi(&mut b, V(x0));
    let ahx = i(&mut b, BinOp::And, hx, 0x7fff_ffff);
    // |x| >= 0.6744.
    let big = i(&mut b, BinOp::GeS, ahx, 0x3FE5_9428);
    let neg = i(&mut b, BinOp::LtS, hx, 0);
    let x = var(&mut b, V(x0));
    let y = var(&mut b, V(y0));
    b.if_(l(big), |b| {
        b.if_(l(neg), |b| {
            super::dsl::set(b, x, -x);
            super::dsl::set(b, y, -y);
        });
        super::dsl::set(b, x, (PIO4 - x) + (PIO4_LO - y));
        super::dsl::set(b, y, 0.0);
    });
    let z = f(&mut b, x * x);
    let w = f(&mut b, z * z);
    let r = f(
        &mut b,
        T[1] + w * (T[3] + w * (T[5] + w * (T[7] + w * (T[9] + w * T[11])))),
    );
    let v = f(
        &mut b,
        z * (T[2] + w * (T[4] + w * (T[6] + w * (T[8] + w * (T[10] + w * T[12]))))),
    );
    let s = f(&mut b, z * x);
    let r = f(&mut b, y + z * (s * (r + v) + y) + s * T[0]);
    let w = f(&mut b, x + r);
    b.if_(l(big), |b| {
        let odd = of_int(b, l(odd));
        let s = f(b, 1.0 - 2.0 * odd);
        let v = f(b, s - 2.0 * (x + (r - w * w / (w + s))));
        b.if_else(l(neg), |b| ret(b, -v), |b| ret(b, v));
    });
    let even = b.un(UnOp::Eqz, ValTy::I32, l(odd));
    b.if_(l(even), |b| b.ret(vec![l(w.0)]));
    // -1.0/(x+r) has up to 2ulp error, so compute it accurately.
    let w0 = zero_low(&mut b, w);
    let v = f(&mut b, r - (w0 - x));
    let a = f(&mut b, -1.0 / w);
    let a0 = zero_low(&mut b, a);
    ret(&mut b, a0 + a * (1.0 + a0 * w0 + a0 * v));
    b.finish()
}

/// libm's `zero_low_word`.
fn zero_low(b: &mut FnBuilder, x: V) -> V {
    super::dsl::low_zero(b, x)
}
