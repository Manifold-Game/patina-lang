//! `exp`, `ln`, `pow` and `sqrt`: libm 0.2.16's `exp`, `log`, `pow` and `scalbn`
//! (its generic one, for `f64`), line for line; `sqrt` is the IEEE square root,
//! correctly rounded on every host, which is what libm's is.

// The constants are libm's, digit for digit, so a reader can hold them against it.
#![allow(clippy::excessive_precision)]
// libm writes π/2, ln 2 and 1/ln 2 out as digits (some split in two parts), and
// `x - x` and `(x - x) / (x - x)` to make the NaN it means: here each is an
// operation of the function built, not of the compiler's.
#![allow(clippy::approx_constant, clippy::eq_op)]

use super::dsl::{
    V, abs, bits, cmp, f, from_bits, from_hi, hi, i, is_nan, lo, low_zero, of_int, ret, set,
    sqrt as root, to_int, var, with_hi,
};
use super::{EXP, LN, POW, SCALBN, SQRT};
use crate::build::{FnBuilder, i32c, i64c, l};
use crate::{BinOp, Expr, Function, Local, UnOp, ValTy};

/// `sqrt(x)`.
pub(super) fn sqrt() -> Function {
    let mut b = FnBuilder::new(SQRT, vec![ValTy::F64], vec![ValTy::F64]);
    let x = V(b.param(0));
    let s = root(&mut b, x);
    b.ret(vec![l(s.0)]);
    b.finish()
}

/// 2^1023.
const X1P1023: f64 = f64::from_bits(0x7fe0_0000_0000_0000);

/// libm's generic `scalbn(x, n)` for `f64`: `x·2^n`.
pub(super) fn scalbn() -> Function {
    let mut b = FnBuilder::new(SCALBN, vec![ValTy::F64, ValTy::I32], vec![ValTy::F64]);
    let x0 = V(b.param(0));
    let x = var(&mut b, x0);
    let n = b.set(ValTy::I32, Expr::Op(l(b.param(1))));
    // 2^-1022 · 2^53: scaling toward 0 by it never goes subnormal.
    let mul = f64::from_bits(1 << 52) * f64::from_bits((53 + 1023) << 52);
    let add = 1022 - 53;
    let step = |b: &mut FnBuilder, by: f64, k: i32| {
        set(b, x, x * by);
        b.assign(n, Expr::Bin(BinOp::Add, ValTy::I32, l(n), i32c(k)));
    };
    let over = i(&mut b, BinOp::GtS, n, 1023);
    b.if_else(
        l(over),
        |b| {
            step(b, X1P1023, -1023);
            let over = i(b, BinOp::GtS, n, 1023);
            b.if_(l(over), |b| {
                step(b, X1P1023, -1023);
                let over = i(b, BinOp::GtS, n, 1023);
                b.if_(l(over), |b| b.assign(n, Expr::Op(i32c(1023))));
            });
        },
        |b| {
            let under = i(b, BinOp::LtS, n, -1022);
            b.if_(l(under), |b| {
                step(b, mul, add);
                let under = i(b, BinOp::LtS, n, -1022);
                b.if_(l(under), |b| {
                    step(b, mul, add);
                    let under = i(b, BinOp::LtS, n, -1022);
                    b.if_(l(under), |b| b.assign(n, Expr::Op(i32c(-1022))));
                });
            });
        },
    );
    // 2^n, by its bits.
    let e = i(&mut b, BinOp::Add, n, 1023);
    let e = b.un(UnOp::ExtendU, ValTy::I32, l(e));
    let e = b.bin64(BinOp::Shl, l(e), i64c(52));
    let scale = from_bits(&mut b, l(e));
    ret(&mut b, x * scale);
    b.finish()
}

/// `scalbn(x, n)`.
fn call_scalbn(b: &mut FnBuilder, x: V, n: Local) -> V {
    V(b.call_fn(SCALBN, vec![l(x.0), l(n)], &[ValTy::F64])[0])
}

const LN2HI: f64 = 6.93147180369123816490e-01;
const LN2LO: f64 = 1.90821492927058770002e-10;
const INVLN2: f64 = 1.44269504088896338700e+00;
const P1: f64 = 1.66666666666666019037e-01;
const P2: f64 = -2.77777777770155933842e-03;
const P3: f64 = 6.61375632143793436117e-05;
const P4: f64 = -1.65339022054652515390e-06;
const P5: f64 = 4.13813679705723846039e-08;

/// libm's `exp`.
pub(super) fn exp() -> Function {
    let mut b = FnBuilder::new(EXP, vec![ValTy::F64], vec![ValTy::F64]);
    let x0 = V(b.param(0));
    let h = hi(&mut b, x0);
    let neg = i(&mut b, BinOp::LtS, h, 0);
    let hx = i(&mut b, BinOp::And, h, 0x7fff_ffff);
    // |x| >= 708.39 or NaN.
    let big = i(&mut b, BinOp::GeS, hx, 0x4086_232b);
    b.if_(l(big), |b| {
        let nan = is_nan(b, x0);
        b.if_(l(nan), |b| b.ret(vec![l(x0.0)]));
        // Overflow.
        let over = cmp(b, BinOp::GtS, x0, 709.782712893383973096);
        b.if_(l(over), |b| ret(b, x0 * X1P1023));
        // Underflow.
        let under = cmp(b, BinOp::LtS, x0, -745.13321910194110842);
        b.if_(l(under), |b| ret(b, 0.));
    });
    let x = var(&mut b, x0);
    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let (hi_, lo_) = (var(&mut b, 0.0), var(&mut b, 0.0));
    // |x| > 0.5 ln2.
    let reduce = i(&mut b, BinOp::GtS, hx, 0x3fd6_2e42);
    b.if_else(
        l(reduce),
        |b| {
            // |x| >= 1.5 ln2.
            let far = i(b, BinOp::GeS, hx, 0x3ff0_a2b2);
            b.if_else(
                l(far),
                |b| {
                    let half = var(b, 0.5);
                    b.if_(l(neg), |b| set(b, half, -0.5));
                    let kk = to_int(b, INVLN2 * x + half);
                    b.assign(k, Expr::Op(l(kk)));
                },
                |b| {
                    // 1 - sign - sign.
                    let s2 = i(b, BinOp::Add, neg, neg);
                    let kk = i(b, BinOp::Sub, 1, s2);
                    b.assign(k, Expr::Op(l(kk)));
                },
            );
            let kf = of_int(b, l(k));
            set(b, hi_, x - kf * LN2HI);
            set(b, lo_, kf * LN2LO);
            set(b, x, hi_ - lo_);
        },
        |b| {
            // |x| > 2^-28.
            let some = i(b, BinOp::GtS, hx, 0x3e30_0000);
            b.if_else(l(some), |b| set(b, hi_, x), |b| ret(b, 1. + x));
        },
    );
    let xx = f(&mut b, x * x);
    let c = f(
        &mut b,
        x - xx * (P1 + xx * (P2 + xx * (P3 + xx * (P4 + xx * P5)))),
    );
    let y = f(&mut b, 1. + (x * c / (2. - c) - lo_ + hi_));
    let none = b.un(UnOp::Eqz, ValTy::I32, l(k));
    b.if_(l(none), |b| b.ret(vec![l(y.0)]));
    let out = call_scalbn(&mut b, y, k);
    b.ret(vec![l(out.0)]);
    b.finish()
}

const LN2_HI: f64 = 6.93147180369123816490e-01;
const LN2_LO: f64 = 1.90821492927058770002e-10;
const LG1: f64 = 6.666666666666735130e-01;
const LG2: f64 = 3.999999999940941908e-01;
const LG3: f64 = 2.857142874366239149e-01;
const LG4: f64 = 2.222219843214978396e-01;
const LG5: f64 = 1.818357216161805012e-01;
const LG6: f64 = 1.531383769920937332e-01;
const LG7: f64 = 1.479819860511658591e-01;

/// libm's `log`: the natural logarithm, written `ln`.
pub(super) fn ln() -> Function {
    let mut b = FnBuilder::new(LN, vec![ValTy::F64], vec![ValTy::F64]);
    let x0 = V(b.param(0));
    let x = var(&mut b, x0);
    let ui = bits(&mut b, x);
    let ui = b.set(ValTy::I64, Expr::Op(l(ui)));
    let hx = hi(&mut b, x);
    let hx = b.set(ValTy::I32, Expr::Op(l(hx)));
    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
    // x < 2^-1022 (subnormal or zero), or x < 0: `hx < 0x00100000` unsigned, or its
    // sign, is `hx < 0x00100000` signed.
    let low = i(&mut b, BinOp::LtS, hx, 0x0010_0000);
    b.if_else(
        l(low),
        |b| {
            // log(±0) = -inf.
            let twice = b.bin64(BinOp::Shl, l(ui), i64c(1));
            let zero = b.un(UnOp::Eqz, ValTy::I64, l(twice));
            b.if_(l(zero), |b| ret(b, -1. / (x * x)));
            // log(-x) = NaN.
            let neg = i(b, BinOp::LtS, hx, 0);
            b.if_(l(neg), |b| ret(b, (x - x) / 0.0));
            // A subnormal: scale it up.
            b.assign(k, Expr::Bin(BinOp::Sub, ValTy::I32, l(k), i32c(54)));
            set(b, x, x * f64::from_bits(0x4350_0000_0000_0000));
            let u = bits(b, x);
            b.assign(ui, Expr::Op(l(u)));
            let h = hi(b, x);
            b.assign(hx, Expr::Op(l(h)));
        },
        |b| {
            // inf or NaN.
            let top = i(b, BinOp::GeS, hx, 0x7ff0_0000);
            b.if_(l(top), |b| b.ret(vec![l(x.0)]));
            // log(1) = +0.
            let one = i(b, BinOp::Eq, hx, 0x3ff0_0000);
            let low = b.un(UnOp::Wrap, ValTy::I64, l(ui));
            let low = b.un(UnOp::Eqz, ValTy::I32, l(low));
            let one = i(b, BinOp::And, one, low);
            b.if_(l(one), |b| ret(b, 0.));
        },
    );
    // Reduce x into [sqrt(2)/2, sqrt(2)].
    b.assign(
        hx,
        Expr::Bin(
            BinOp::Add,
            ValTy::I32,
            l(hx),
            i32c(0x3ff0_0000 - 0x3fe6_a09e),
        ),
    );
    let e = i(&mut b, BinOp::ShrU, hx, 20);
    let e = i(&mut b, BinOp::Sub, e, 0x3ff);
    b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), l(e)));
    let m = i(&mut b, BinOp::And, hx, 0x000f_ffff);
    let m = i(&mut b, BinOp::Add, m, 0x3fe6_a09e);
    let r = from_bits(&mut b, l(ui));
    let r = with_hi(&mut b, r, l(m));
    let fx = f(&mut b, r - 1.0);
    let hfsq = f(&mut b, 0.5 * fx * fx);
    let s = f(&mut b, fx / (2.0 + fx));
    let z = f(&mut b, s * s);
    let w = f(&mut b, z * z);
    let t1 = f(&mut b, w * (LG2 + w * (LG4 + w * LG6)));
    let t2 = f(&mut b, z * (LG1 + w * (LG3 + w * (LG5 + w * LG7))));
    let r = f(&mut b, t2 + t1);
    let dk = of_int(&mut b, l(k));
    ret(
        &mut b,
        s * (hfsq + r) + dk * LN2_LO - hfsq + fx + dk * LN2_HI,
    );
    b.finish()
}

const BP: [f64; 2] = [1.0, 1.5];
const DP_H: [f64; 2] = [0.0, 5.84962487220764160156e-01];
const DP_L: [f64; 2] = [0.0, 1.35003920212974897128e-08];
const TWO53: f64 = 9007199254740992.0;
const HUGE: f64 = 1.0e300;
const TINY: f64 = 1.0e-300;
const L1: f64 = 5.99999999999994648725e-01;
const L2: f64 = 4.28571428578550184252e-01;
const L3: f64 = 3.33333329818377432918e-01;
const L4: f64 = 2.72728123808534006489e-01;
const L5: f64 = 2.30660745775561754067e-01;
const L6: f64 = 2.06975017800338417784e-01;
const LG2_: f64 = 6.93147180559945286227e-01;
const LG2_H: f64 = 6.93147182464599609375e-01;
const LG2_L: f64 = -1.90465429995776804525e-09;
const OVT: f64 = 8.0085662595372944372e-017;
const CP: f64 = 9.61796693925975554329e-01;
const CP_H: f64 = 9.61796700954437255859e-01;
const CP_L: f64 = -7.02846165095275826516e-09;
const IVLN2: f64 = 1.44269504088896338700e+00;
const IVLN2_H: f64 = 1.44269502162933349609e+00;
const IVLN2_L: f64 = 1.92596299112661746887e-08;

/// An `i32` local set to `v`, to assign later.
fn ivar(b: &mut FnBuilder, v: i32) -> Local {
    b.set(ValTy::I32, Expr::Op(i32c(v)))
}

/// `to = a op c` of `i32`s.
fn iset(b: &mut FnBuilder, to: Local, o: BinOp, a: crate::Operand, c: crate::Operand) {
    b.assign(to, Expr::Bin(o, ValTy::I32, a, c));
}

/// libm's `pow(x, y)`.
pub(super) fn pow() -> Function {
    let mut b = FnBuilder::new(POW, vec![ValTy::F64, ValTy::F64], vec![ValTy::F64]);
    let (x, y) = (V(b.param(0)), V(b.param(1)));
    let (hx, lx) = (hi(&mut b, x), lo(&mut b, x));
    let (hy, ly) = (hi(&mut b, y), lo(&mut b, y));
    let ix = i(&mut b, BinOp::And, hx, 0x7fff_ffff);
    let ix = b.set(ValTy::I32, Expr::Op(l(ix)));
    let iy = i(&mut b, BinOp::And, hy, 0x7fff_ffff);
    let is = |b: &mut FnBuilder, a: Local, v: i32| i(b, BinOp::Eq, a, v);
    let zero = |b: &mut FnBuilder, a: Local| b.un(UnOp::Eqz, ValTy::I32, l(a));
    let both = |b: &mut FnBuilder, a: Local, c: Local| i(b, BinOp::And, a, c);
    let any = |b: &mut FnBuilder, a: Local, c: Local| i(b, BinOp::Or, a, c);

    // x**0 = 1, even for NaN.
    let y0 = any(&mut b, iy, ly);
    let y0 = zero(&mut b, y0);
    b.if_(l(y0), |b| ret(b, 1.0));
    // 1**y = 1, even for NaN.
    let x1 = is(&mut b, hx, 0x3ff0_0000);
    let lx0 = zero(&mut b, lx);
    let x1 = both(&mut b, x1, lx0);
    b.if_(l(x1), |b| ret(b, 1.0));
    // NaN in x or y gives NaN.
    let a = i(&mut b, BinOp::GtS, ix, 0x7ff0_0000);
    let c = is(&mut b, ix, 0x7ff0_0000);
    let lxn = i(&mut b, BinOp::Ne, lx, 0);
    let c = both(&mut b, c, lxn);
    let a = any(&mut b, a, c);
    let d = i(&mut b, BinOp::GtS, iy, 0x7ff0_0000);
    let e = is(&mut b, iy, 0x7ff0_0000);
    let lyn = i(&mut b, BinOp::Ne, ly, 0);
    let e = both(&mut b, e, lyn);
    let d = any(&mut b, d, e);
    let nan = any(&mut b, a, d);
    b.if_(l(nan), |b| ret(b, x + y));

    // When x < 0, whether y is an odd (1) or even (2) integer, or not one (0).
    let yisint = ivar(&mut b, 0);
    let xneg = i(&mut b, BinOp::LtS, hx, 0);
    b.if_(l(xneg), |b| {
        let even = i(b, BinOp::GeS, iy, 0x4340_0000);
        b.if_else(
            l(even),
            |b| b.assign(yisint, Expr::Op(i32c(2))),
            |b| {
                let whole = i(b, BinOp::GeS, iy, 0x3ff0_0000);
                b.if_(l(whole), |b| {
                    let k = i(b, BinOp::ShrS, iy, 20);
                    let k = i(b, BinOp::Sub, k, 0x3ff);
                    let wide = i(b, BinOp::GtS, k, 20);
                    b.if_else(
                        l(wide),
                        |b| {
                            let sh = i(b, BinOp::Sub, 52, k);
                            let j = i(b, BinOp::ShrU, ly, sh);
                            let back = i(b, BinOp::Shl, j, sh);
                            let same = i(b, BinOp::Eq, back, ly);
                            b.if_(l(same), |b| {
                                let odd = i(b, BinOp::And, j, 1);
                                iset(b, yisint, BinOp::Sub, i32c(2), l(odd));
                            });
                        },
                        |b| {
                            let ly0 = b.un(UnOp::Eqz, ValTy::I32, l(ly));
                            b.if_(l(ly0), |b| {
                                let sh = i(b, BinOp::Sub, 20, k);
                                let j = i(b, BinOp::ShrS, iy, sh);
                                let back = i(b, BinOp::Shl, j, sh);
                                let same = i(b, BinOp::Eq, back, iy);
                                b.if_(l(same), |b| {
                                    let odd = i(b, BinOp::And, j, 1);
                                    iset(b, yisint, BinOp::Sub, i32c(2), l(odd));
                                });
                            });
                        },
                    );
                });
            },
        );
    });

    // Special values of y.
    let yplus = i(&mut b, BinOp::GeS, hy, 0);
    let ly0 = zero(&mut b, ly);
    b.if_(l(ly0), |b| {
        // y is ±inf.
        let inf = i(b, BinOp::Eq, iy, 0x7ff0_0000);
        b.if_(l(inf), |b| {
            let d = i(b, BinOp::Sub, ix, 0x3ff0_0000);
            let d = i(b, BinOp::Or, d, lx);
            // (-1)**±inf is 1.
            let one = b.un(UnOp::Eqz, ValTy::I32, l(d));
            b.if_(l(one), |b| ret(b, 1.0));
            // (|x|>1)**+inf = inf, **-inf = 0.
            let above = i(b, BinOp::GeS, ix, 0x3ff0_0000);
            b.if_(l(above), |b| {
                b.if_else(l(yplus), |b| ret(b, y), |b| ret(b, 0.0));
            });
            // (|x|<1)**-inf = inf, **+inf = 0.
            b.if_else(l(yplus), |b| ret(b, 0.0), |b| ret(b, -y));
        });
        // y is ±1.
        let unit = i(b, BinOp::Eq, iy, 0x3ff0_0000);
        b.if_(l(unit), |b| {
            b.if_else(l(yplus), |b| b.ret(vec![l(x.0)]), |b| ret(b, 1.0 / x));
        });
        // y is 2.
        let two = i(b, BinOp::Eq, hy, 0x4000_0000);
        b.if_(l(two), |b| ret(b, x * x));
        // y is 0.5 and x >= +0.
        let half = i(b, BinOp::Eq, hy, 0x3fe0_0000);
        let xplus = i(b, BinOp::GeS, hx, 0);
        let half = i(b, BinOp::And, half, xplus);
        b.if_(l(half), |b| {
            let s = root(b, x);
            b.ret(vec![l(s.0)]);
        });
    });

    let ax = abs(&mut b, x);
    let ax = var(&mut b, ax);
    // Special values of x.
    b.if_(l(lx0), |b| {
        let inf = is(b, ix, 0x7ff0_0000);
        let nil = is(b, ix, 0);
        let one = is(b, ix, 0x3ff0_0000);
        let special = any(b, inf, nil);
        let special = any(b, special, one);
        b.if_(l(special), |b| {
            let z = var(b, ax);
            // z = 1/|x|.
            let yneg = i(b, BinOp::LtS, hy, 0);
            b.if_(l(yneg), |b| set(b, z, 1.0 / z));
            b.if_(l(xneg), |b| {
                let d = i(b, BinOp::Sub, ix, 0x3ff0_0000);
                let d = i(b, BinOp::Or, d, yisint);
                let nan = b.un(UnOp::Eqz, ValTy::I32, l(d));
                b.if_else(
                    l(nan),
                    // (-1)**non-int is NaN.
                    |b| set(b, z, (z - z) / (z - z)),
                    |b| {
                        // (x<0)**odd = -(|x|**odd).
                        let odd = i(b, BinOp::Eq, yisint, 1);
                        b.if_(l(odd), |b| set(b, z, -z));
                    },
                );
            });
            b.ret(vec![l(z.0)]);
        });
    });

    // The sign of the result.
    let s = var(&mut b, 1.0);
    b.if_(l(xneg), |b| {
        // (x<0)**(non-int) is NaN.
        let none = b.un(UnOp::Eqz, ValTy::I32, l(yisint));
        b.if_(l(none), |b| ret(b, (x - x) / (x - x)));
        // (x<0)**(odd int).
        let odd = i(b, BinOp::Eq, yisint, 1);
        b.if_(l(odd), |b| set(b, s, -1.0));
    });

    let (t1, t2) = (var(&mut b, 0.0), var(&mut b, 0.0));
    let ypos = i(&mut b, BinOp::GtS, hy, 0);
    let yneg = i(&mut b, BinOp::LtS, hy, 0);
    // |y| is huge.
    let huge = i(&mut b, BinOp::GtS, iy, 0x41e0_0000);
    b.if_else(
        l(huge),
        |b| {
            // |y| > 2^64: must overflow or underflow.
            let past = i(b, BinOp::GtS, iy, 0x43f0_0000);
            b.if_(l(past), |b| {
                let below = i(b, BinOp::LeS, ix, 0x3fef_ffff);
                b.if_(l(below), |b| {
                    b.if_else(l(yneg), |b| ret(b, HUGE * HUGE), |b| ret(b, TINY * TINY));
                });
                let above = i(b, BinOp::GeS, ix, 0x3ff0_0000);
                b.if_(l(above), |b| {
                    b.if_else(l(ypos), |b| ret(b, HUGE * HUGE), |b| ret(b, TINY * TINY));
                });
            });
            // Over or underflow if x is not close to one.
            let below = i(b, BinOp::LtS, ix, 0x3fef_ffff);
            b.if_(l(below), |b| {
                b.if_else(
                    l(yneg),
                    |b| ret(b, s * HUGE * HUGE),
                    |b| ret(b, s * TINY * TINY),
                );
            });
            let above = i(b, BinOp::GtS, ix, 0x3ff0_0000);
            b.if_(l(above), |b| {
                b.if_else(
                    l(ypos),
                    |b| ret(b, s * HUGE * HUGE),
                    |b| ret(b, s * TINY * TINY),
                );
            });
            // Now |1-x| is tiny <= 2**-20, suffice to compute log(x) by
            // x-x^2/2+x^3/3-x^4/4.
            let t = f(b, ax - 1.0);
            let w = f(
                b,
                (t * t) * (0.5 - t * (0.3333333333333333333333 - t * 0.25)),
            );
            let u = f(b, IVLN2_H * t);
            let v = f(b, t * IVLN2_L - w * IVLN2);
            let uv = f(b, u + v);
            let lz = low_zero(b, uv);
            set(b, t1, lz);
            set(b, t2, v - (t1 - u));
        },
        |b| {
            let n = ivar(b, 0);
            // A subnormal x.
            let sub = i(b, BinOp::LtS, ix, 0x0010_0000);
            b.if_(l(sub), |b| {
                set(b, ax, ax * TWO53);
                iset(b, n, BinOp::Sub, l(n), i32c(53));
                let h = hi(b, ax);
                b.assign(ix, Expr::Op(l(h)));
            });
            let e = i(b, BinOp::ShrS, ix, 20);
            let e = i(b, BinOp::Sub, e, 0x3ff);
            iset(b, n, BinOp::Add, l(n), l(e));
            let j = i(b, BinOp::And, ix, 0x000f_ffff);
            // Normalize ix.
            iset(b, ix, BinOp::Or, l(j), i32c(0x3ff0_0000));
            // |x| < sqrt(3/2) is k 0, |x| < sqrt(3) is k 1, else k 0 of the next
            // power of two.
            let k = ivar(b, 0);
            let first = i(b, BinOp::LeS, j, 0x3988E);
            let past = zero(b, first);
            b.if_(l(past), |b| {
                let second = i(b, BinOp::LtS, j, 0xBB67A);
                b.if_else(
                    l(second),
                    |b| b.assign(k, Expr::Op(i32c(1))),
                    |b| {
                        iset(b, n, BinOp::Add, l(n), i32c(1));
                        iset(b, ix, BinOp::Sub, l(ix), i32c(0x0010_0000));
                    },
                );
            });
            let axh = with_hi(b, ax, l(ix));
            set(b, ax, axh);
            // bp[k], dp_h[k], dp_l[k].
            let (bp, dp_h, dp_l) = (var(b, BP[0]), var(b, DP_H[0]), var(b, DP_L[0]));
            b.if_(l(k), |b| {
                set(b, bp, BP[1]);
                set(b, dp_h, DP_H[1]);
                set(b, dp_l, DP_L[1]);
            });
            // ss = s_h + s_l = (x-1)/(x+1) or (x-1.5)/(x+1.5).
            let u = f(b, ax - bp);
            let v = f(b, 1.0 / (ax + bp));
            let ss = f(b, u * v);
            let s_h = low_zero(b, ss);
            // t_h = ax + bp[k] high.
            let h = i(b, BinOp::ShrU, ix, 1);
            let h = i(b, BinOp::Or, h, 0x2000_0000);
            let h = i(b, BinOp::Add, h, 0x0008_0000);
            let kk = i(b, BinOp::Shl, k, 18);
            let h = i(b, BinOp::Add, h, kk);
            let t_h = from_hi(b, l(h));
            let t_l = f(b, ax - (t_h - bp));
            let s_l = f(b, v * ((u - s_h * t_h) - s_h * t_l));
            // log(ax).
            let s2 = f(b, ss * ss);
            let r = var(
                b,
                s2 * s2 * (L1 + s2 * (L2 + s2 * (L3 + s2 * (L4 + s2 * (L5 + s2 * L6))))),
            );
            set(b, r, r + s_l * (s_h + ss));
            let s2 = f(b, s_h * s_h);
            let th = f(b, 3.0 + s2 + r);
            let t_h = low_zero(b, th);
            let t_l = f(b, r - ((t_h - 3.0) - s2));
            // u+v = ss*(1+...).
            let u = f(b, s_h * t_h);
            let v = f(b, s_l * t_h + t_l * ss);
            // 2/(3log2)*(ss+...).
            let uv = f(b, u + v);
            let p_h = low_zero(b, uv);
            let p_l = f(b, v - (p_h - u));
            let z_h = f(b, CP_H * p_h);
            let z_l = f(b, CP_L * p_h + p_l * CP + dp_l);
            // log2(ax) = (ss+..)*2/(3*log2) = n + dp_h + z_h + z_l.
            let t = of_int(b, l(n));
            let sum = f(b, ((z_h + z_l) + dp_h) + t);
            let lz = low_zero(b, sum);
            set(b, t1, lz);
            set(b, t2, z_l - (((t1 - t) - dp_h) - z_h));
        },
    );

    // Split up y into y1+y2 and compute (y1+y2)*(t1+t2).
    let y1 = low_zero(&mut b, y);
    let p_l = f(&mut b, (y - y1) * t1 + y * t2);
    let p_h = var(&mut b, y1 * t1);
    let z = f(&mut b, p_l + p_h);
    let j = hi(&mut b, z);
    let zi = lo(&mut b, z);
    let big = i(&mut b, BinOp::GeS, j, 0x4090_0000);
    b.if_else(
        l(big),
        |b| {
            // z >= 1024.
            let d = i(b, BinOp::Sub, j, 0x4090_0000);
            let d = i(b, BinOp::Or, d, zi);
            let over = i(b, BinOp::Ne, d, 0);
            b.if_(l(over), |b| ret(b, s * HUGE * HUGE));
            let over = cmp(b, BinOp::GtS, p_l + OVT, z - p_h);
            b.if_(l(over), |b| ret(b, s * HUGE * HUGE));
        },
        |b| {
            let aj = i(b, BinOp::And, j, 0x7fff_ffff);
            let low = i(b, BinOp::GeS, aj, 0x4090_cc00);
            b.if_(l(low), |b| {
                // z <= -1075.
                let d = i(b, BinOp::Sub, j, 0xc090_cc00_u32);
                let d = i(b, BinOp::Or, d, zi);
                let under = i(b, BinOp::Ne, d, 0);
                b.if_(l(under), |b| ret(b, s * TINY * TINY));
                let under = cmp(b, BinOp::LeS, p_l, z - p_h);
                b.if_(l(under), |b| ret(b, s * TINY * TINY));
            });
        },
    );

    // Compute 2**(p_h+p_l).
    let ij = i(&mut b, BinOp::And, j, 0x7fff_ffff);
    let k = i(&mut b, BinOp::ShrS, ij, 20);
    let k = i(&mut b, BinOp::Sub, k, 0x3ff);
    let k = b.set(ValTy::I32, Expr::Op(l(k)));
    let n = ivar(&mut b, 0);
    // |z| > 0.5: set n = [z+0.5].
    let half = i(&mut b, BinOp::GtS, ij, 0x3fe0_0000);
    b.if_(l(half), |b| {
        let k1 = i(b, BinOp::Add, k, 1);
        let add = i(b, BinOp::ShrS, 0x0010_0000, k1);
        iset(b, n, BinOp::Add, l(j), l(add));
        // The new k for n.
        let nk = i(b, BinOp::And, n, 0x7fff_ffff);
        let nk = i(b, BinOp::ShrS, nk, 20);
        iset(b, k, BinOp::Sub, l(nk), i32c(0x3ff));
        let mask = i(b, BinOp::ShrS, 0x000f_ffff, k);
        let mask = i(b, BinOp::Xor, mask, -1);
        let th = i(b, BinOp::And, n, mask);
        let t = from_hi(b, l(th));
        let m = i(b, BinOp::And, n, 0x000f_ffff);
        let m = i(b, BinOp::Or, m, 0x0010_0000);
        let sh = i(b, BinOp::Sub, 20, k);
        iset(b, n, BinOp::ShrS, l(m), l(sh));
        let jneg = i(b, BinOp::LtS, j, 0);
        b.if_(l(jneg), |b| iset(b, n, BinOp::Sub, i32c(0), l(n)));
        set(b, p_h, p_h - t);
    });
    let pl_ph = f(&mut b, p_l + p_h);
    let t = low_zero(&mut b, pl_ph);
    let u = f(&mut b, t * LG2_H);
    let v = f(&mut b, (p_l - (t - p_h)) * LG2_ + t * LG2_L);
    let z = var(&mut b, u + v);
    let w = f(&mut b, v - (z - u));
    let t = f(&mut b, z * z);
    let t1 = f(
        &mut b,
        z - t * (P1 + t * (P2 + t * (P3 + t * (P4 + t * P5)))),
    );
    let r = f(&mut b, (z * t1) / (t1 - 2.0) - (w + z * w));
    set(&mut b, z, 1.0 - (r - z));
    let jz = hi(&mut b, z);
    let n20 = i(&mut b, BinOp::Shl, n, 20);
    let jz = i(&mut b, BinOp::Add, jz, n20);
    let e = i(&mut b, BinOp::ShrS, jz, 20);
    let sub = i(&mut b, BinOp::LeS, e, 0);
    b.if_else(
        l(sub),
        // A subnormal output.
        |b| {
            let sc = call_scalbn(b, z, n);
            set(b, z, sc);
        },
        |b| {
            let zh = with_hi(b, z, l(jz));
            set(b, z, zh);
        },
    );
    ret(&mut b, s * z);
    b.finish()
}
