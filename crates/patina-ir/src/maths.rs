//! The language's maths functions [P7]: each is the engine's deterministic version,
//! written out in PIR so every host computes the same bits. The engine's simulation
//! takes its transcendentals from `manifold-det`, which routes them through the
//! `libm` crate (a port of FreeBSD's msun); these are line-for-line ports of the
//! same functions. Only `+`, `-`, `*`, `/` and the square root of `f64`s, which IEEE
//! 754 rounds the same way everywhere and which neither wasm nor the interpreter
//! fuses, and integer operations on the floats' bits: no host's own `sin` is ever
//! asked.
//!
//! `sin`, `cos` and `tan` are libm 0.2.16's (`k_sin`, `k_cos`, `k_tan`,
//! `rem_pio2`, `rem_pio2_large`) bit for bit for every argument: past 2^20·π/2 (about
//! 1.6 million radians) libm reduces the argument with `rem_pio2_large`, Payne and
//! Hanek's method on a 1,584-bit table of 2/π, and so does this port, the table and
//! its scratch arrays in a data segment of the module (`large`). `asin`, `acos`,
//! `atan`, `atan2`, `exp`, `log` (written `ln`), `pow` and `sqrt` are libm's for every
//! argument too.
//!
//! Named `patina.rt.*`: they are the runtime's, calling nothing of the host's. Each
//! is in a module only when its code calls it ([`used`]), and the large reduction's
//! data segment only when `sin`, `cos` or `tan` is.

// The constants are libm's, digit for digit, so a reader can hold them against it.
#![allow(clippy::excessive_precision)]

mod dsl;
mod exp_log;
mod inverse;
mod large;
mod trig;

use std::collections::BTreeSet;

use crate::build::{FnBuilder, i32c, i64c, l};
use crate::{BinOp, Callee, DataId, Expr, Function, Inst, Local, Module, Operand, UnOp, ValTy};

/// `sin(x: f64) -> f64`: the sine of `x` radians.
pub const SIN: &str = "patina.rt.sin";
/// `cos(x: f64) -> f64`: the cosine of `x` radians.
pub const COS: &str = "patina.rt.cos";
/// `tan(x: f64) -> f64`: the tangent of `x` radians.
pub const TAN: &str = "patina.rt.tan";
/// `asin(x: f64) -> f64`: the angle in radians whose sine is `x`.
pub const ASIN: &str = "patina.rt.asin";
/// `acos(x: f64) -> f64`: the angle in radians whose cosine is `x`.
pub const ACOS: &str = "patina.rt.acos";
/// `atan(x: f64) -> f64`: the angle in radians whose tangent is `x`.
pub const ATAN: &str = "patina.rt.atan";
/// `atan2(y: f64, x: f64) -> f64`: the angle in radians of the point (x, y).
pub const ATAN2: &str = "patina.rt.atan2";
/// `exp(x: f64) -> f64`: e to the `x`.
pub const EXP: &str = "patina.rt.exp";
/// `ln(x: f64) -> f64`: the natural logarithm, libm's `log`.
pub const LN: &str = "patina.rt.ln";
/// `pow(x: f64, y: f64) -> f64`: `x` to the `y`.
pub const POW: &str = "patina.rt.pow";
/// `sqrt(x: f64) -> f64`: the square root.
pub const SQRT: &str = "patina.rt.sqrt";
/// `sin_k(x, y, iy: i32) -> f64`: libm's `k_sin`, the sine of `x + y` for
/// |x| ≤ π/4 (`y` ignored when `iy` is 0).
const SIN_K: &str = "patina.rt.sin_k";
/// `cos_k(x, y) -> f64`: libm's `k_cos`, the cosine of `x + y` for |x| ≤ π/4.
const COS_K: &str = "patina.rt.cos_k";
/// `tan_k(x, y, odd: i32) -> f64`: libm's `k_tan`.
const TAN_K: &str = "patina.rt.tan_k";
/// `rem_pio2(x) -> (n: i32, y0, y1)`: `x` less `n` quarter turns, as `y0 + y1`.
const REM_PIO2: &str = "patina.rt.rem_pio2";
/// `rem_pio2_medium(x, ix: i32) -> (n, y0, y1)`: `rem_pio2` by rounding x·2/π.
const MEDIUM: &str = "patina.rt.rem_pio2_medium";
/// `rem_pio2_large(x, ix: i32) -> (n, y0, y1)`: `rem_pio2` past 2^20·π/2, by
/// libm's `rem_pio2_large` (reads and writes the module's data segment [`large`]).
const LARGE: &str = "patina.rt.rem_pio2_large";
/// `scalbn(x, n: i32) -> f64`: libm's `x·2^n`.
const SCALBN: &str = "patina.rt.scalbn";

/// The functions the language names, as code calls them.
pub const NAMED: [&str; 11] = [SIN, COS, TAN, ASIN, ACOS, ATAN, ATAN2, EXP, LN, POW, SQRT];

/// Every one, as the interpreter's front puts them all in, with the large reduction's
/// data segment put in `m`.
pub fn functions(m: &mut Module) -> Vec<Function> {
    let table = m.data(large::data());
    all(table)
}

/// Every one, the large reduction reading the segment `table`.
fn all(table: DataId) -> Vec<Function> {
    vec![
        sin(),
        trig::cos(),
        trig::tan(),
        inverse::asin(),
        inverse::acos(),
        inverse::atan(),
        inverse::atan2(),
        exp_log::exp(),
        exp_log::ln(),
        exp_log::pow(),
        exp_log::sqrt(),
        sin_k(),
        cos_k(),
        trig::k_tan(),
        rem_pio2(),
        medium(),
        large::rem_pio2_large(table),
        exp_log::scalbn(),
    ]
}

/// The functions `name` calls, all the way down.
fn needs(name: &str) -> &'static [&'static str] {
    match name {
        n if n == SIN || n == COS => &[SIN_K, COS_K, REM_PIO2, MEDIUM, LARGE, SCALBN],
        n if n == TAN => &[TAN_K, REM_PIO2, MEDIUM, LARGE, SCALBN],
        n if n == ATAN2 => &[ATAN],
        n if n == EXP || n == POW => &[SCALBN],
        _ => &[],
    }
}

/// The maths functions `m`'s functions call, with the ones they call, and no others;
/// when they include the large reduction, its data segment is put in `m`.
pub fn used(m: &mut Module) -> Vec<Function> {
    let mut called = BTreeSet::new();
    for f in &m.functions {
        let mut lists: Vec<&[Inst]> = vec![&f.body];
        while let Some(list) = lists.pop() {
            for i in list {
                match i {
                    Inst::Call {
                        callee: Callee::Func(name),
                        ..
                    } if NAMED.contains(&name.as_str()) => {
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
    for name in called.clone() {
        for f in needs(&name) {
            called.insert(f.to_string());
        }
    }
    if called.is_empty() {
        return Vec::new();
    }
    // The segment only when the large reduction reads it; else no segment's id is used.
    let table = if called.contains(LARGE) {
        m.data(large::data())
    } else {
        DataId(u32::MAX)
    };
    all(table)
        .into_iter()
        .filter(|f| called.contains(&f.name))
        .collect()
}

fn fc(x: f64) -> Operand {
    Operand::F64(x.to_bits())
}

/// `a op b` of two `f64`s, in a new local.
fn f(b: &mut FnBuilder, op: BinOp, a: Operand, c: Operand) -> Local {
    b.set(ValTy::F64, Expr::Bin(op, ValTy::F64, a, c))
}

fn add(b: &mut FnBuilder, a: Operand, c: Operand) -> Local {
    f(b, BinOp::Add, a, c)
}
fn sub(b: &mut FnBuilder, a: Operand, c: Operand) -> Local {
    f(b, BinOp::Sub, a, c)
}
fn mul(b: &mut FnBuilder, a: Operand, c: Operand) -> Local {
    f(b, BinOp::Mul, a, c)
}

/// `(x.to_bits() >> shift) as i32`.
fn bits_shr(b: &mut FnBuilder, x: Operand, shift: i64) -> Local {
    let bits = b.un(UnOp::F64Bits, ValTy::F64, x);
    let top = b.bin64(BinOp::ShrU, l(bits), i64c(shift));
    b.un(UnOp::Wrap, ValTy::I64, l(top))
}

/// The high word of `x` without its sign, `(x.to_bits() >> 32) as u32 & 0x7fffffff`:
/// never negative, so a signed comparison of it is libm's unsigned one.
fn high_word(b: &mut FnBuilder, x: Operand) -> Local {
    let hi = bits_shr(b, x, 32);
    b.bin32(BinOp::And, l(hi), i32c(0x7fff_ffff))
}

/// `(x.to_bits() >> 52) as i32 & 0x7ff`: the biased exponent.
fn exponent(b: &mut FnBuilder, x: Operand) -> Local {
    let e = bits_shr(b, x, 52);
    b.bin32(BinOp::And, l(e), i32c(0x7ff))
}

const S1: f64 = -1.666_666_666_666_663_243_48e-1;
const S2: f64 = 8.333_333_333_322_489_461_24e-3;
const S3: f64 = -1.984_126_982_985_794_931_34e-4;
const S4: f64 = 2.755_731_370_707_006_767_89e-6;
const S5: f64 = -2.505_076_025_340_686_341_95e-8;
const S6: f64 = 1.589_690_995_211_550_102_21e-10;

const C1: f64 = 4.166_666_666_666_660_190_37e-2;
const C2: f64 = -1.388_888_888_887_410_957_49e-3;
const C3: f64 = 2.480_158_728_947_672_941_78e-5;
const C4: f64 = -2.755_731_435_139_066_330_35e-7;
const C5: f64 = 2.087_572_321_298_174_827_90e-9;
const C6: f64 = -1.135_964_755_778_819_482_65e-11;

const TO_INT: f64 = 1.5 / 2.220_446_049_250_313_1e-16;
/// 2/π, by its bits as libm writes them beside the constant (`FRAC_2_PI`'s too).
const INV_PIO2: f64 = f64::from_bits(0x3FE4_5F30_6DC9_C883);
const PIO2_1: f64 = 1.570_796_326_734_125_614_17;
const PIO2_1T: f64 = 6.077_100_506_506_192_249_32e-11;
const PIO2_2: f64 = 6.077_100_506_303_965_976_60e-11;
const PIO2_2T: f64 = 2.022_266_248_795_950_631_54e-21;
const PIO2_3: f64 = 2.022_266_248_711_166_455_80e-21;
const PIO2_3T: f64 = 8.478_427_660_368_899_569_97e-32;

fn sin() -> Function {
    let mut b = FnBuilder::new(SIN, vec![ValTy::F64], vec![ValTy::F64]);
    let x = b.param(0);
    let ix = high_word(&mut b, l(x));
    // |x| ~< π/4.
    let small = b.bin32(BinOp::LeS, l(ix), i32c(0x3fe9_21fb));
    b.if_(l(small), |b| {
        // |x| < 2^-26: x itself.
        let tiny = b.bin32(BinOp::LtS, l(ix), i32c(0x3e50_0000));
        b.if_(l(tiny), |b| b.ret(vec![l(x)]));
        let s = b.call_fn(SIN_K, vec![l(x), fc(0.0), i32c(0)], &[ValTy::F64]);
        b.ret(vec![l(s[0])]);
    });
    // sin(inf or NaN) is NaN.
    let nan = b.bin32(BinOp::GeS, l(ix), i32c(0x7ff0_0000));
    b.if_(l(nan), |b| {
        let d = sub(b, l(x), l(x));
        b.ret(vec![l(d)]);
    });
    let r = b.call_fn(REM_PIO2, vec![l(x)], &[ValTy::I32, ValTy::F64, ValTy::F64]);
    let (n, y0, y1) = (r[0], r[1], r[2]);
    let q = b.bin32(BinOp::And, l(n), i32c(3));
    let odd = b.bin32(BinOp::And, l(q), i32c(1));
    let half = b.bin32(BinOp::And, l(q), i32c(2));
    let out = b.local(ValTy::F64);
    b.if_else(
        l(odd),
        |b| {
            let c = b.call_fn(COS_K, vec![l(y0), l(y1)], &[ValTy::F64]);
            b.assign(out, Expr::Op(l(c[0])));
        },
        |b| {
            let s = b.call_fn(SIN_K, vec![l(y0), l(y1), i32c(1)], &[ValTy::F64]);
            b.assign(out, Expr::Op(l(s[0])));
        },
    );
    b.if_(l(half), |b| {
        b.assign(out, Expr::Un(UnOp::FNeg, ValTy::F64, l(out)));
    });
    b.ret(vec![l(out)]);
    b.finish()
}

fn sin_k() -> Function {
    let mut b = FnBuilder::new(
        SIN_K,
        vec![ValTy::F64, ValTy::F64, ValTy::I32],
        vec![ValTy::F64],
    );
    let (x, y, iy) = (b.param(0), b.param(1), b.param(2));
    let z = mul(&mut b, l(x), l(x));
    let w = mul(&mut b, l(z), l(z));
    // r = S2 + z*(S3 + z*S4) + z*w*(S5 + z*S6)
    let a = mul(&mut b, l(z), fc(S4));
    let a = add(&mut b, fc(S3), l(a));
    let a = mul(&mut b, l(z), l(a));
    let a = add(&mut b, fc(S2), l(a));
    let c = mul(&mut b, l(z), fc(S6));
    let c = add(&mut b, fc(S5), l(c));
    let zw = mul(&mut b, l(z), l(w));
    let c = mul(&mut b, l(zw), l(c));
    let r = add(&mut b, l(a), l(c));
    let v = mul(&mut b, l(z), l(x));
    let zero = b.un(UnOp::Eqz, ValTy::I32, l(iy));
    b.if_(l(zero), |b| {
        // x + v*(S1 + z*r)
        let t = mul(b, l(z), l(r));
        let t = add(b, fc(S1), l(t));
        let t = mul(b, l(v), l(t));
        let t = add(b, l(x), l(t));
        b.ret(vec![l(t)]);
    });
    // x - ((z*(0.5*y - v*r) - y) - v*S1)
    let hy = mul(&mut b, fc(0.5), l(y));
    let vr = mul(&mut b, l(v), l(r));
    let t = sub(&mut b, l(hy), l(vr));
    let t = mul(&mut b, l(z), l(t));
    let t = sub(&mut b, l(t), l(y));
    let vs = mul(&mut b, l(v), fc(S1));
    let t = sub(&mut b, l(t), l(vs));
    let t = sub(&mut b, l(x), l(t));
    b.ret(vec![l(t)]);
    b.finish()
}

fn cos_k() -> Function {
    let mut b = FnBuilder::new(COS_K, vec![ValTy::F64, ValTy::F64], vec![ValTy::F64]);
    let (x, y) = (b.param(0), b.param(1));
    let z = mul(&mut b, l(x), l(x));
    let w = mul(&mut b, l(z), l(z));
    // r = z*(C1 + z*(C2 + z*C3)) + w*w*(C4 + z*(C5 + z*C6))
    let a = mul(&mut b, l(z), fc(C3));
    let a = add(&mut b, fc(C2), l(a));
    let a = mul(&mut b, l(z), l(a));
    let a = add(&mut b, fc(C1), l(a));
    let a = mul(&mut b, l(z), l(a));
    let c = mul(&mut b, l(z), fc(C6));
    let c = add(&mut b, fc(C5), l(c));
    let c = mul(&mut b, l(z), l(c));
    let c = add(&mut b, fc(C4), l(c));
    let ww = mul(&mut b, l(w), l(w));
    let c = mul(&mut b, l(ww), l(c));
    let r = add(&mut b, l(a), l(c));
    // hz = 0.5*z; w = 1 - hz; w + (((1 - w) - hz) + (z*r - x*y))
    let hz = mul(&mut b, fc(0.5), l(z));
    let w = sub(&mut b, fc(1.0), l(hz));
    let t = sub(&mut b, fc(1.0), l(w));
    let t = sub(&mut b, l(t), l(hz));
    let zr = mul(&mut b, l(z), l(r));
    let xy = mul(&mut b, l(x), l(y));
    let u = sub(&mut b, l(zr), l(xy));
    let t = add(&mut b, l(t), l(u));
    let t = add(&mut b, l(w), l(t));
    b.ret(vec![l(t)]);
    b.finish()
}

fn medium() -> Function {
    let mut b = FnBuilder::new(
        MEDIUM,
        vec![ValTy::F64, ValTy::I32],
        vec![ValTy::I32, ValTy::F64, ValTy::F64],
    );
    let (x, ix) = (b.param(0), b.param(1));
    // rint(x/(π/2)), round to nearest.
    let tmp = mul(&mut b, l(x), fc(INV_PIO2));
    let tmp = add(&mut b, l(tmp), fc(TO_INT));
    let f_n = sub(&mut b, l(tmp), fc(TO_INT));
    let n = b.un(UnOp::F64ToI64, ValTy::F64, l(f_n));
    let n = b.un(UnOp::Wrap, ValTy::I64, l(n));
    let fp = mul(&mut b, l(f_n), fc(PIO2_1));
    let r0 = sub(&mut b, l(x), l(fp));
    let r = b.set(ValTy::F64, Expr::Op(l(r0)));
    let w0 = mul(&mut b, l(f_n), fc(PIO2_1T));
    let w = b.set(ValTy::F64, Expr::Op(l(w0)));
    let y00 = sub(&mut b, l(r), l(w));
    let y0 = b.set(ValTy::F64, Expr::Op(l(y00)));
    let ey = exponent(&mut b, l(y0));
    let ex = b.bin32(BinOp::ShrU, l(ix), i32c(20));
    // One more round of π/2's digits, good to 33 more bits.
    let round = |b: &mut FnBuilder, p: f64, pt: f64| {
        let t = b.set(ValTy::F64, Expr::Op(l(r)));
        let fp = mul(b, l(f_n), fc(p));
        b.assign(w, Expr::Op(l(fp)));
        b.assign(r, Expr::Bin(BinOp::Sub, ValTy::F64, l(t), l(w)));
        // w = f_n*pt - ((t - r) - w)
        let fpt = mul(b, l(f_n), fc(pt));
        let d = sub(b, l(t), l(r));
        let d = sub(b, l(d), l(w));
        b.assign(w, Expr::Bin(BinOp::Sub, ValTy::F64, l(fpt), l(d)));
        b.assign(y0, Expr::Bin(BinOp::Sub, ValTy::F64, l(r), l(w)));
    };
    let lost = b.bin32(BinOp::Sub, l(ex), l(ey));
    let more = b.bin32(BinOp::GtS, l(lost), i32c(16));
    b.if_(l(more), |b| {
        round(b, PIO2_2, PIO2_2T);
        let ey = exponent(b, l(y0));
        let lost = b.bin32(BinOp::Sub, l(ex), l(ey));
        let more = b.bin32(BinOp::GtS, l(lost), i32c(49));
        b.if_(l(more), |b| round(b, PIO2_3, PIO2_3T));
    });
    let y1 = sub(&mut b, l(r), l(y0));
    let y1 = sub(&mut b, l(y1), l(w));
    b.ret(vec![l(n), l(y0), l(y1)]);
    b.finish()
}

/// `x - k·π/2` (`k` positive) or `x + k·π/2` (negative), two rounds: libm's cases
/// for |x| up to 9π/4.
fn near(b: &mut FnBuilder, x: Local, k: i32) {
    let m = f64::from(k.abs());
    let (p, pt) = (m * PIO2_1, m * PIO2_1T);
    let (y0, y1) = if k > 0 {
        let z = sub(b, l(x), fc(p));
        let y0 = sub(b, l(z), fc(pt));
        let d = sub(b, l(z), l(y0));
        (y0, sub(b, l(d), fc(pt)))
    } else {
        let z = add(b, l(x), fc(p));
        let y0 = add(b, l(z), fc(pt));
        let d = sub(b, l(z), l(y0));
        (y0, add(b, l(d), fc(pt)))
    };
    b.ret(vec![i32c(k), l(y0), l(y1)]);
}

fn rem_pio2() -> Function {
    let mut b = FnBuilder::new(
        REM_PIO2,
        vec![ValTy::F64],
        vec![ValTy::I32, ValTy::F64, ValTy::F64],
    );
    let x = b.param(0);
    let sign = bits_shr(&mut b, l(x), 63);
    let neg = b.bin32(BinOp::Ne, l(sign), i32c(0));
    let ix = high_word(&mut b, l(x));
    let medium = |b: &mut FnBuilder| {
        let r = b.call_fn(
            MEDIUM,
            vec![l(x), l(ix)],
            &[ValTy::I32, ValTy::F64, ValTy::F64],
        );
        b.ret(vec![l(r[0]), l(r[1]), l(r[2])]);
    };
    // Return the `k`-quarter-turn case, `-k` when x is negative.
    let either = |b: &mut FnBuilder, k: i32| {
        b.if_else(l(neg), |b| near(b, x, -k), |b| near(b, x, k));
    };
    // |x| ~<= 5π/4.
    let c = b.bin32(BinOp::LeS, l(ix), i32c(0x400f_6a7a));
    b.if_(l(c), |b| {
        // |x| ~= π/2 or 2π/2: cancellation, so the medium case.
        let lo = b.bin32(BinOp::And, l(ix), i32c(0xfffff));
        let c = b.bin32(BinOp::Eq, l(lo), i32c(0x921fb));
        b.if_(l(c), medium);
        // |x| ~<= 3π/4.
        let c = b.bin32(BinOp::LeS, l(ix), i32c(0x4002_d97c));
        b.if_else(l(c), |b| either(b, 1), |b| either(b, 2));
    });
    // |x| ~<= 9π/4.
    let c = b.bin32(BinOp::LeS, l(ix), i32c(0x401c_463b));
    b.if_(l(c), |b| {
        // |x| ~<= 7π/4.
        let c = b.bin32(BinOp::LeS, l(ix), i32c(0x4015_fdbc));
        b.if_else(
            l(c),
            |b| {
                // |x| ~= 3π/2.
                let c = b.bin32(BinOp::Eq, l(ix), i32c(0x4012_d97c));
                b.if_(l(c), medium);
                either(b, 3);
            },
            |b| {
                // |x| ~= 4π/2.
                let c = b.bin32(BinOp::Eq, l(ix), i32c(0x4019_21fb));
                b.if_(l(c), medium);
                either(b, 4);
            },
        );
    });
    // |x| ~< 2^20·π/2: medium size.
    let c = b.bin32(BinOp::LtS, l(ix), i32c(0x4139_21fb));
    b.if_(l(c), medium);
    // Inf or NaN (`sin` answers those itself).
    let c = b.bin32(BinOp::GeS, l(ix), i32c(0x7ff0_0000));
    b.if_(l(c), |b| {
        let d = sub(b, l(x), l(x));
        b.ret(vec![i32c(0), l(d), l(d)]);
    });
    // All other (large) arguments.
    let r = b.call_fn(
        LARGE,
        vec![l(x), l(ix)],
        &[ValTy::I32, ValTy::F64, ValTy::F64],
    );
    b.ret(vec![l(r[0]), l(r[1]), l(r[2])]);
    b.finish()
}
