//! `asin`, `acos`, `atan` and `atan2`: libm 0.2.16's, line for line.

// The constants are libm's, digit for digit, so a reader can hold them against it.
#![allow(clippy::excessive_precision)]
// libm writes π/2, ln 2 and 1/ln 2 out as digits (some split in two parts), and
// `x - x` and `(x - x) / (x - x)` to make the NaN it means: here each is an
// operation of the function built, not of the compiler's.
#![allow(clippy::approx_constant, clippy::eq_op)]

use super::dsl::{F, V, abs, f, hi, i, is_nan, lo, low_zero, ret, set, sqrt, var};
use super::{ACOS, ASIN, ATAN, ATAN2};
use crate::build::{FnBuilder, i32c, l};
use crate::{BinOp, Expr, Function, Local, ValTy};

const PIO2_HI: f64 = 1.57079632679489655800e+00;
const PIO2_LO: f64 = 6.12323399573676603587e-17;
const PS0: f64 = 1.66666666666666657415e-01;
const PS1: f64 = -3.25565818622400915405e-01;
const PS2: f64 = 2.01212532134862925881e-01;
const PS3: f64 = -4.00555345006794114027e-02;
const PS4: f64 = 7.91534994289814532176e-04;
const PS5: f64 = 3.47933107596021167570e-05;
const QS1: f64 = -2.40339491173441421878e+00;
const QS2: f64 = 2.02094576023350569471e+00;
const QS3: f64 = -6.88283971605453293030e-01;
const QS4: f64 = 7.70381505559019352791e-02;
/// 2^-120, by its bits as libm writes it.
const X1P_120: f64 = f64::from_bits(0x3870_0000_0000_0000);

/// libm's `comp_r` (asin) and `r` (acos), the same rational function.
fn r(b: &mut FnBuilder, z: V) -> F {
    let p = f(
        b,
        z * (PS0 + z * (PS1 + z * (PS2 + z * (PS3 + z * (PS4 + z * PS5))))),
    );
    let q = f(b, 1.0 + z * (QS1 + z * (QS2 + z * (QS3 + z * QS4))));
    p / q
}

/// `if c { then } else { otherwise }`, each returning.
fn either(b: &mut FnBuilder, c: Local, then: impl Into<F>, otherwise: impl Into<F>) {
    let (then, otherwise) = (then.into(), otherwise.into());
    b.if_else(l(c), |b| ret(b, then), |b| ret(b, otherwise));
}

/// libm's `asin`.
pub(super) fn asin() -> Function {
    let mut b = FnBuilder::new(ASIN, vec![ValTy::F64], vec![ValTy::F64]);
    let x = V(b.param(0));
    let hx = hi(&mut b, x);
    let ix = i(&mut b, BinOp::And, hx, 0x7fff_ffff);
    // |x| >= 1 or NaN.
    let big = i(&mut b, BinOp::GeS, ix, 0x3ff0_0000);
    b.if_(l(big), |b| {
        let lx = lo(b, x);
        let d = i(b, BinOp::Sub, ix, 0x3ff0_0000);
        let d = i(b, BinOp::Or, d, lx);
        let one = b.un(crate::UnOp::Eqz, ValTy::I32, l(d));
        // asin(1) = ±π/2 with inexact.
        either(b, one, x * PIO2_HI + X1P_120, 0.0 / (x - x));
    });
    // |x| < 0.5.
    let half = i(&mut b, BinOp::LtS, ix, 0x3fe0_0000);
    b.if_(l(half), |b| {
        let above = i(b, BinOp::GeS, ix, 0x0010_0000);
        let below = i(b, BinOp::LtS, ix, 0x3e50_0000);
        let tiny = i(b, BinOp::And, above, below);
        b.if_(l(tiny), |b| b.ret(vec![l(x.0)]));
        let xx = f(b, x * x);
        let rr = r(b, xx);
        ret(b, x + x * rr);
    });
    // 1 > |x| >= 0.5.
    let ax = abs(&mut b, x);
    let z = f(&mut b, (1.0 - ax) * 0.5);
    let s = sqrt(&mut b, z);
    let rz = r(&mut b, z);
    let rz = f(&mut b, rz);
    let out = var(&mut b, 0.0);
    // |x| > 0.975.
    let near = i(&mut b, BinOp::GeS, ix, 0x3fef_3333);
    b.if_else(
        l(near),
        |b| set(b, out, PIO2_HI - (2. * (s + s * rz) - PIO2_LO)),
        |b| {
            let ff = low_zero(b, s);
            let c = f(b, (z - ff * ff) / (s + ff));
            set(
                b,
                out,
                0.5 * PIO2_HI - (2.0 * s * rz - (PIO2_LO - 2.0 * c) - (0.5 * PIO2_HI - 2.0 * ff)),
            );
        },
    );
    let neg = i(&mut b, BinOp::LtS, hx, 0);
    either(&mut b, neg, -out, out);
    b.finish()
}

/// libm's `acos`.
pub(super) fn acos() -> Function {
    let mut b = FnBuilder::new(ACOS, vec![ValTy::F64], vec![ValTy::F64]);
    let x = V(b.param(0));
    let hx = hi(&mut b, x);
    let neg = i(&mut b, BinOp::LtS, hx, 0);
    let ix = i(&mut b, BinOp::And, hx, 0x7fff_ffff);
    // |x| >= 1 or NaN.
    let big = i(&mut b, BinOp::GeS, ix, 0x3ff0_0000);
    b.if_(l(big), |b| {
        let lx = lo(b, x);
        let d = i(b, BinOp::Sub, ix, 0x3ff0_0000);
        let d = i(b, BinOp::Or, d, lx);
        let one = b.un(crate::UnOp::Eqz, ValTy::I32, l(d));
        b.if_(l(one), |b| either(b, neg, 2. * PIO2_HI + X1P_120, 0.0));
        ret(b, 0. / (x - x));
    });
    // |x| < 0.5.
    let half = i(&mut b, BinOp::LtS, ix, 0x3fe0_0000);
    b.if_(l(half), |b| {
        // |x| < 2^-57.
        let tiny = i(b, BinOp::LeS, ix, 0x3c60_0000);
        b.if_(l(tiny), |b| ret(b, PIO2_HI + X1P_120));
        let xx = f(b, x * x);
        let rr = r(b, xx);
        let rr = f(b, rr);
        ret(b, PIO2_HI - (x - (PIO2_LO - x * rr)));
    });
    // x < -0.5.
    b.if_(l(neg), |b| {
        let z = f(b, (1.0 + x) * 0.5);
        let s = sqrt(b, z);
        let rz = r(b, z);
        let w = f(b, rz * s - PIO2_LO);
        ret(b, 2. * (PIO2_HI - (s + w)));
    });
    // x > 0.5.
    let z = f(&mut b, (1.0 - x) * 0.5);
    let s = sqrt(&mut b, z);
    let df = low_zero(&mut b, s);
    let c = f(&mut b, (z - df * df) / (s + df));
    let rz = r(&mut b, z);
    let w = f(&mut b, rz * s + c);
    ret(&mut b, 2. * (df + w));
    b.finish()
}

const ATANHI: [f64; 4] = [
    4.63647609000806093515e-01,
    7.85398163397448278999e-01,
    9.82793723247329054082e-01,
    1.57079632679489655800e+00,
];
const ATANLO: [f64; 4] = [
    2.26987774529616870924e-17,
    3.06161699786838301793e-17,
    1.39033110312309984516e-17,
    6.12323399573676603587e-17,
];
const AT: [f64; 11] = [
    3.33333333333329318027e-01,
    -1.99999999998764832476e-01,
    1.42857142725034663711e-01,
    -1.11111104054623557880e-01,
    9.09088713343650656196e-02,
    -7.69187620504482999495e-02,
    6.66107313738753120669e-02,
    -5.83357013379057348645e-02,
    4.97687799461593236017e-02,
    -3.65315727442169155270e-02,
    1.62858201153657823623e-02,
];

/// libm's `atan`.
pub(super) fn atan() -> Function {
    let mut b = FnBuilder::new(ATAN, vec![ValTy::F64], vec![ValTy::F64]);
    let x0 = V(b.param(0));
    let hx = hi(&mut b, x0);
    let neg = i(&mut b, BinOp::LtS, hx, 0);
    let ix = i(&mut b, BinOp::And, hx, 0x7fff_ffff);
    // |x| >= 2^66, or NaN.
    let huge = i(&mut b, BinOp::GeS, ix, 0x4410_0000);
    b.if_(l(huge), |b| {
        let nan = is_nan(b, x0);
        b.if_(l(nan), |b| b.ret(vec![l(x0.0)]));
        // libm's `0x1p-120f` written as these bits: a subnormal, which the sum
        // rounds away.
        let z = f(b, ATANHI[3] + f64::from_bits(0x0380_0000));
        either(b, neg, -z, z);
    });
    let x = var(&mut b, x0);
    // The table entry the reduction picked: `id` (-1 for none), and its two parts.
    let id = b.set(ValTy::I32, Expr::Op(i32c(-1)));
    let (th, tl) = (var(&mut b, 0.0), var(&mut b, 0.0));
    let pick = |b: &mut FnBuilder, k: usize, to: F| {
        set(b, x, to);
        b.assign(id, Expr::Op(i32c(k as i32)));
        set(b, th, ATANHI[k]);
        set(b, tl, ATANLO[k]);
    };
    // |x| < 0.4375.
    let small = i(&mut b, BinOp::LtS, ix, 0x3fdc_0000);
    b.if_else(
        l(small),
        |b| {
            // |x| < 2^-27.
            let tiny = i(b, BinOp::LtS, ix, 0x3e40_0000);
            b.if_(l(tiny), |b| b.ret(vec![l(x0.0)]));
        },
        |b| {
            let ax = abs(b, x0);
            set(b, x, ax);
            // |x| < 1.1875.
            let lt = i(b, BinOp::LtS, ix, 0x3ff3_0000);
            b.if_else(
                l(lt),
                |b| {
                    // 7/16 <= |x| < 11/16.
                    let lt = i(b, BinOp::LtS, ix, 0x3fe6_0000);
                    b.if_else(
                        l(lt),
                        |b| pick(b, 0, (2. * x - 1.) / (2. + x)),
                        |b| pick(b, 1, (x - 1.) / (x + 1.)),
                    );
                },
                |b| {
                    // |x| < 2.4375.
                    let lt = i(b, BinOp::LtS, ix, 0x4003_8000);
                    b.if_else(
                        l(lt),
                        |b| pick(b, 2, (x - 1.5) / (1. + 1.5 * x)),
                        |b| pick(b, 3, -1. / x),
                    );
                },
            );
        },
    );
    let z = f(&mut b, x * x);
    let w = f(&mut b, z * z);
    let s1 = f(
        &mut b,
        z * (AT[0] + w * (AT[2] + w * (AT[4] + w * (AT[6] + w * (AT[8] + w * AT[10]))))),
    );
    let s2 = f(
        &mut b,
        w * (AT[1] + w * (AT[3] + w * (AT[5] + w * (AT[7] + w * AT[9])))),
    );
    let none = i(&mut b, BinOp::LtS, id, 0);
    b.if_(l(none), |b| ret(b, x - x * (s1 + s2)));
    let z = f(&mut b, th - (x * (s1 + s2) - tl - x));
    either(&mut b, neg, -z, z);
    b.finish()
}

const PI: f64 = 3.1415926535897931160E+00;
const PI_LO: f64 = 1.2246467991473531772E-16;

/// libm's `atan2(y, x)`.
pub(super) fn atan2() -> Function {
    let mut b = FnBuilder::new(ATAN2, vec![ValTy::F64, ValTy::F64], vec![ValTy::F64]);
    let (y, x) = (V(b.param(0)), V(b.param(1)));
    let nx = is_nan(&mut b, x);
    let ny = is_nan(&mut b, y);
    let nan = i(&mut b, BinOp::Or, nx, ny);
    b.if_(l(nan), |b| ret(b, x + y));
    let (ix0, lx) = (hi(&mut b, x), lo(&mut b, x));
    let (iy0, ly) = (hi(&mut b, y), lo(&mut b, y));
    // x = 1.0.
    let d = i(&mut b, BinOp::Sub, ix0, 0x3ff0_0000);
    let d = i(&mut b, BinOp::Or, d, lx);
    let one = b.un(crate::UnOp::Eqz, ValTy::I32, l(d));
    b.if_(l(one), |b| {
        let a = b.call_fn(ATAN, vec![l(y.0)], &[ValTy::F64]);
        b.ret(vec![l(a[0])]);
    });
    // 2·sign(x) + sign(y).
    let sy = i(&mut b, BinOp::ShrU, iy0, 31);
    let sy = i(&mut b, BinOp::And, sy, 1);
    let sx = i(&mut b, BinOp::ShrU, ix0, 30);
    let sx = i(&mut b, BinOp::And, sx, 2);
    let m = i(&mut b, BinOp::Or, sy, sx);
    let ix = i(&mut b, BinOp::And, ix0, 0x7fff_ffff);
    let iy = i(&mut b, BinOp::And, iy0, 0x7fff_ffff);
    // By `m`, each case returning: [m = 0, 1, 2, 3].
    let by_m = |b: &mut FnBuilder, cases: [F; 4]| {
        let [c0, c1, c2, c3] = cases;
        for (k, c) in [(0, c0), (1, c1), (2, c2)] {
            let is = i(b, BinOp::Eq, m, k);
            b.if_(l(is), |b| ret(b, c));
        }
        ret(b, c3);
    };
    let odd = i(&mut b, BinOp::And, m, 1);
    let half_pi = |b: &mut FnBuilder| either(b, odd, -PI / 2.0, PI / 2.0);
    // y = ±0.
    let yz = i(&mut b, BinOp::Or, iy, ly);
    let yz = b.un(crate::UnOp::Eqz, ValTy::I32, l(yz));
    b.if_(l(yz), |b| {
        by_m(b, [y.into(), y.into(), PI.into(), (-PI).into()]);
    });
    // x = ±0.
    let xz = i(&mut b, BinOp::Or, ix, lx);
    let xz = b.un(crate::UnOp::Eqz, ValTy::I32, l(xz));
    b.if_(l(xz), half_pi);
    // x = ±inf.
    let xinf = i(&mut b, BinOp::Eq, ix, 0x7ff0_0000);
    let yinf = i(&mut b, BinOp::Eq, iy, 0x7ff0_0000);
    b.if_(l(xinf), |b| {
        b.if_(l(yinf), |b| {
            by_m(
                b,
                [
                    (PI / 4.0).into(),
                    (-PI / 4.0).into(),
                    (3.0 * PI / 4.0).into(),
                    (-3.0 * PI / 4.0).into(),
                ],
            );
        });
        by_m(b, [0.0.into(), (-0.0).into(), PI.into(), (-PI).into()]);
    });
    // |y/x| > 2^64, or y = ±inf.
    let ix64 = i(&mut b, BinOp::Add, ix, 64 << 20);
    let steep = i(&mut b, BinOp::LtU, ix64, iy);
    let steep = i(&mut b, BinOp::Or, steep, yinf);
    b.if_(l(steep), half_pi);
    // z = atan(|y/x|), or 0 when x < 0 and |y/x| < 2^-64.
    let z = var(&mut b, 0.0);
    let xneg = i(&mut b, BinOp::And, m, 2);
    let iy64 = i(&mut b, BinOp::Add, iy, 64 << 20);
    let flat = i(&mut b, BinOp::LtU, iy64, ix);
    let zero = b.bin32(BinOp::Ne, l(xneg), i32c(0));
    let zero = i(&mut b, BinOp::And, zero, flat);
    let not_zero = b.un(crate::UnOp::Eqz, ValTy::I32, l(zero));
    b.if_(l(not_zero), |b| {
        let q = abs(b, y / x);
        let a = b.call_fn(ATAN, vec![l(q.0)], &[ValTy::F64]);
        set(b, z, V(a[0]));
    });
    by_m(&mut b, [z.into(), -z, PI - (z - PI_LO), (z - PI_LO) - PI]);
    b.finish()
}
