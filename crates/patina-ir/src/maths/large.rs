//! libm 0.2.16's large-argument reduction: `rem_pio2`'s tail past 2^20·π/2 and
//! `rem_pio2_large` (FreeBSD's `k_rem_pio2`, Payne and Hanek's method) for a double,
//! `prec` 1, line for line. It reads 2/π from a table of 24-bit pieces and works in four
//! arrays (`f`, `q`, `iq`, `fq`); here they are one data segment of the module
//! ([`data`]), the table and the arrays' scratch, which the function writes before it
//! reads: nothing in it outlives a call, as the module's memory contract asks.

// The constants are libm's, digit for digit, so a reader can hold them against it.
#![allow(clippy::excessive_precision)]

use super::dsl::{F, V, cmp, f, from_bits, i, of_int, op, set, to_int, var};
use super::{LARGE, SCALBN};
use crate::build::{FnBuilder, i32c, i64c, l};
use crate::{BinOp, DataId, Expr, Function, Inst, Local, MemTy, Operand, UnOp, ValTy};

/// libm's `IPIO2`, the first 66 entries (all a double's reduction reads: the table
/// libm keeps on 32-bit targets; its 64-bit one goes on for a quad's): the
/// (24·i)-th to (24·i+23)-th bits of 2/π after the point.
const IPIO2: [i32; 66] = [
    0xA2F983, 0x6E4E44, 0x1529FC, 0x2757D1, 0xF534DD, 0xC0DB62, 0x95993C, 0x439041, 0xFE5163,
    0xABDEBB, 0xC561B7, 0x246E3A, 0x424DD2, 0xE00649, 0x2EEA09, 0xD1921C, 0xFE1DEB, 0x1CB129,
    0xA73EE8, 0x8235F5, 0x2EBB44, 0x84E99C, 0x7026B4, 0x5F7E41, 0x3991D6, 0x398353, 0x39F49C,
    0x845F8B, 0xBDF928, 0x3B1FF8, 0x97FFDE, 0x05980F, 0xEF2F11, 0x8B5A0A, 0x6D1F6D, 0x367ECF,
    0x27CB09, 0xB74F46, 0x3F669E, 0x5FEA2D, 0x7527BA, 0xC7EBE5, 0xF17B3D, 0x0739F7, 0x8A5292,
    0xEA6BFB, 0x5FB11F, 0x8D5D08, 0x560330, 0x46FC7B, 0x6BABF0, 0xCFBC20, 0x9AF436, 0x1DA9E3,
    0x91615E, 0xE61B08, 0x659985, 0x5F14A0, 0x68408D, 0xFFD880, 0x4D7327, 0x310606, 0x1556CA,
    0x73A8C9, 0x60E27B, 0xC08C6B,
];

/// libm's `PIO2`: π/2 cut into 24-bit pieces.
const PIO2: [f64; 8] = [
    1.57079625129699707031e+00, /* 0x3FF921FB, 0x40000000 */
    7.54978941586159635335e-08, /* 0x3E74442D, 0x00000000 */
    5.39030252995776476554e-15, /* 0x3CF84698, 0x80000000 */
    3.28200341580791294123e-22, /* 0x3B78CC51, 0x60000000 */
    1.27065575308067607349e-29, /* 0x39F01B83, 0x80000000 */
    1.22933308981111328932e-36, /* 0x387A2520, 0x40000000 */
    2.73370053816464559624e-44, /* 0x36E38222, 0x80000000 */
    2.16741683877804819444e-51, /* 0x3569F31D, 0x00000000 */
];

/// Where each array lies in the segment, in bytes. `fq` shares `f`'s twenty slots:
/// `f` is read only until the recomputation loop ends, and `fq` written only after.
const PIO2_AT: u32 = 0;
const F_AT: u32 = PIO2_AT + 8 * 8;
const Q_AT: u32 = F_AT + 20 * 8;
const IQ_AT: u32 = Q_AT + 20 * 8;
const IPIO2_AT: u32 = IQ_AT + 20 * 4;
const LEN: u32 = IPIO2_AT + 66 * 4;

/// `jk` for a double (libm's `INIT_JK[1]`), and `jp`, the same.
const JK: i32 = 4;

/// The segment `rem_pio2_large` reads and writes: `PIO2`, the scratch of `f`, `q` and
/// `iq` (zeros), and `IPIO2`.
pub(super) fn data() -> Vec<u8> {
    let mut d = Vec::with_capacity(LEN as usize);
    for p in PIO2 {
        d.extend_from_slice(&p.to_bits().to_le_bytes());
    }
    d.resize(IPIO2_AT as usize, 0);
    for t in IPIO2 {
        d.extend_from_slice(&t.to_le_bytes());
    }
    debug_assert_eq!(d.len(), LEN as usize);
    d
}

/// An array of the segment: where it starts, and its slots' width.
#[derive(Clone, Copy)]
struct Arr {
    at: u32,
    shift: i32,
}

const F_ARR: Arr = Arr { at: F_AT, shift: 3 };
const FQ_ARR: Arr = F_ARR;
const Q_ARR: Arr = Arr { at: Q_AT, shift: 3 };
const PIO2_ARR: Arr = Arr {
    at: PIO2_AT,
    shift: 3,
};
const IQ_ARR: Arr = Arr {
    at: IQ_AT,
    shift: 2,
};
const IPIO2_ARR: Arr = Arr {
    at: IPIO2_AT,
    shift: 2,
};

/// The segment, by its id.
struct Mem(DataId);

impl Mem {
    /// The address of slot `k` of `a`, less `a`'s start (which goes in the offset).
    fn addr(&self, b: &mut FnBuilder, a: Arr, k: Operand) -> Local {
        let by = b.bin32(BinOp::Shl, k, i32c(a.shift));
        b.bin32(BinOp::Add, Operand::Data(self.0), l(by))
    }
    fn get_f(&self, b: &mut FnBuilder, a: Arr, k: Operand) -> V {
        let p = self.addr(b, a, k);
        V(b.load(MemTy::F64, l(p), a.at))
    }
    fn put_f(&self, b: &mut FnBuilder, a: Arr, k: Operand, v: impl Into<F>) {
        let v = op(b, v.into());
        let p = self.addr(b, a, k);
        b.store(MemTy::F64, l(p), a.at, v);
    }
    fn get_i(&self, b: &mut FnBuilder, a: Arr, k: Operand) -> Local {
        let p = self.addr(b, a, k);
        b.load(MemTy::I32, l(p), a.at)
    }
    fn put_i(&self, b: &mut FnBuilder, a: Arr, k: Operand, v: Operand) {
        let p = self.addr(b, a, k);
        b.store(MemTy::I32, l(p), a.at, v);
    }
}

/// An `i32` local to assign later.
fn ivar(b: &mut FnBuilder, v: Operand) -> Local {
    b.set(ValTy::I32, Expr::Op(v))
}

/// `to = a op c` of `i32`s.
fn iset(b: &mut FnBuilder, to: Local, o: BinOp, a: Operand, c: Operand) {
    b.assign(to, Expr::Bin(o, ValTy::I32, a, c));
}

/// libm's `scalbn(x, n)`.
fn scalbn(b: &mut FnBuilder, x: impl Into<F>, n: Operand) -> V {
    let x = op(b, x.into());
    V(b.call_fn(SCALBN, vec![x, n], &[ValTy::F64])[0])
}

const X1P24: f64 = 16_777_216.0;
const X1P_24: f64 = 1.0 / 16_777_216.0;

/// `rem_pio2_large(x: f64, ix: i32) -> (n, y0, y1)`: libm's `rem_pio2` for |x| at
/// least 2^20·π/2 and finite (`ix`, the high word of |x|): `x` split into three
/// 24-bit pieces, `rem_pio2_large` of them, and the sign put back.
pub(super) fn rem_pio2_large(table: DataId) -> Function {
    let mut fb = FnBuilder::new(
        LARGE,
        vec![ValTy::F64, ValTy::I32],
        vec![ValTy::I32, ValTy::F64, ValTy::F64],
    );
    let m = Mem(table);
    let (x, ix) = (fb.param(0), fb.param(1));
    let b = &mut fb;

    // rem_pio2: z = scalbn(|x|, -ilogb(x) + 23), and its three 24-bit pieces.
    let ux = b.un(UnOp::F64Bits, ValTy::F64, l(x));
    let ui = b.bin64(BinOp::And, l(ux), i64c(((!1u64) >> 12) as i64));
    let ui = b.bin64(BinOp::Or, l(ui), i64c((0x3ff + 23) << 52));
    let z = from_bits(b, l(ui));
    let z = var(b, z);
    let tx0 = to_int(b, z);
    let tx0 = of_int(b, l(tx0));
    set(b, z, (z - tx0) * X1P24);
    let tx1 = to_int(b, z);
    let tx1 = of_int(b, l(tx1));
    set(b, z, (z - tx1) * X1P24);
    let tx2 = f(b, z);
    // Skip zero pieces at the end (the first is never zero): jx = nx - 1.
    let jx = ivar(b, i32c(2));
    let zero2 = cmp(b, BinOp::Eq, tx2, 0.0);
    b.if_(l(zero2), |b| {
        b.assign(jx, Expr::Op(i32c(1)));
        let zero1 = cmp(b, BinOp::Eq, tx1, 0.0);
        b.if_(l(zero1), |b| b.assign(jx, Expr::Op(i32c(0))));
    });
    let hx = b.bin32(BinOp::ShrS, l(ix), i32c(20));
    let e0 = i(b, BinOp::Sub, hx, 0x3ff + 23);

    // rem_pio2_large from here, prec 1: jk = jp = 4.
    // jv = max(0, (e0 - 3)/24); q0 = e0 - 24·(jv + 1).
    let e3 = i(b, BinOp::Sub, e0, 3);
    let jv = b.bin32(BinOp::DivS, l(e3), i32c(24));
    let below = i(b, BinOp::LtS, jv, 0);
    b.if_(l(below), |b| b.assign(jv, Expr::Op(i32c(0))));
    let jv1 = i(b, BinOp::Add, jv, 1);
    let jv24 = i(b, BinOp::Mul, jv1, 24);
    let q0 = b.bin32(BinOp::Sub, l(e0), l(jv24));
    let q0 = ivar(b, l(q0));

    // q[k] = Σ_{j ≤ jx} x[j]·f[jx + k - j].
    let dot = |b: &mut FnBuilder, k: Local| {
        let fw = var(b, 0.0);
        let at = b.bin32(BinOp::Add, l(jx), l(k));
        let fk = m.get_f(b, F_ARR, l(at));
        set(b, fw, fw + tx0 * fk);
        let one = i(b, BinOp::GeS, jx, 1);
        b.if_(l(one), |b| {
            let at1 = i(b, BinOp::Sub, at, 1);
            let fk = m.get_f(b, F_ARR, l(at1));
            set(b, fw, fw + tx1 * fk);
        });
        let two = i(b, BinOp::GeS, jx, 2);
        b.if_(l(two), |b| {
            let at2 = i(b, BinOp::Sub, at, 2);
            let fk = m.get_f(b, F_ARR, l(at2));
            set(b, fw, fw + tx2 * fk);
        });
        m.put_f(b, Q_ARR, l(k), fw);
    };

    // f[0..=jx + jk] = ipio2[jv - jx..], 0 before the table.
    let j = b.bin32(BinOp::Sub, l(jv), l(jx));
    let j = ivar(b, l(j));
    let last = i(b, BinOp::Add, jx, JK);
    let k = ivar(b, i32c(0));
    b.loop_(|b| {
        let done = i(b, BinOp::GtS, k, last);
        b.emit(Inst::BrIf(l(done), 1));
        let v = var(b, 0.0);
        let inside = i(b, BinOp::GeS, j, 0);
        b.if_(l(inside), |b| {
            let t = m.get_i(b, IPIO2_ARR, l(j));
            let t = of_int(b, l(t));
            set(b, v, t);
        });
        m.put_f(b, F_ARR, l(k), v);
        iset(b, j, BinOp::Add, l(j), i32c(1));
        iset(b, k, BinOp::Add, l(k), i32c(1));
        b.emit(Inst::Br(0));
    });
    // q[0..=jk].
    b.assign(k, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = i(b, BinOp::GtS, k, JK);
        b.emit(Inst::BrIf(l(done), 1));
        dot(b, k);
        iset(b, k, BinOp::Add, l(k), i32c(1));
        b.emit(Inst::Br(0));
    });

    let jz = ivar(b, i32c(JK));
    let z = var(b, 0.0);
    let fw = var(b, 0.0);
    let n = ivar(b, i32c(0));
    let ih = ivar(b, i32c(0));
    // 'recompute: Br(0) at its top level goes round, Br(1) leaves.
    b.loop_(|b| {
        // Distill q[] into iq[], reversingly.
        let ii = ivar(b, i32c(0));
        let zq = m.get_f(b, Q_ARR, l(jz));
        set(b, z, zq);
        let jj = ivar(b, l(jz));
        b.loop_(|b| {
            let done = i(b, BinOp::LtS, jj, 1);
            b.emit(Inst::BrIf(l(done), 1));
            let t = to_int(b, X1P_24 * z);
            let t = of_int(b, l(t));
            set(b, fw, t);
            let piece = to_int(b, z - X1P24 * fw);
            m.put_i(b, IQ_ARR, l(ii), l(piece));
            let j1 = i(b, BinOp::Sub, jj, 1);
            let qj = m.get_f(b, Q_ARR, l(j1));
            set(b, z, qj + fw);
            iset(b, ii, BinOp::Add, l(ii), i32c(1));
            iset(b, jj, BinOp::Sub, l(jj), i32c(1));
            b.emit(Inst::Br(0));
        });
        // Compute n.
        let s = scalbn(b, z, l(q0));
        set(b, z, s);
        let eighth = f(b, z * 0.125);
        let fl = V(b.un(UnOp::FFloor, ValTy::F64, l(eighth.0)));
        set(b, z, z - 8.0 * fl);
        let whole = to_int(b, z);
        b.assign(n, Expr::Op(l(whole)));
        let nf = of_int(b, l(n));
        set(b, z, z - nf);
        b.assign(ih, Expr::Op(i32c(0)));
        let top = i(b, BinOp::Sub, jz, 1);
        let pos = i(b, BinOp::GtS, q0, 0);
        b.if_else(
            l(pos),
            |b| {
                // Need iq[jz-1] to determine n.
                let sh = b.bin32(BinOp::Sub, i32c(24), l(q0));
                let it = m.get_i(b, IQ_ARR, l(top));
                let t = b.bin32(BinOp::ShrS, l(it), l(sh));
                iset(b, n, BinOp::Add, l(n), l(t));
                let back = b.bin32(BinOp::Shl, l(t), l(sh));
                let left = b.bin32(BinOp::Sub, l(it), l(back));
                m.put_i(b, IQ_ARR, l(top), l(left));
                let sh = b.bin32(BinOp::Sub, i32c(23), l(q0));
                let h = b.bin32(BinOp::ShrS, l(left), l(sh));
                b.assign(ih, Expr::Op(l(h)));
            },
            |b| {
                let zero = i(b, BinOp::Eq, q0, 0);
                b.if_else(
                    l(zero),
                    |b| {
                        let it = m.get_i(b, IQ_ARR, l(top));
                        iset(b, ih, BinOp::ShrS, l(it), i32c(23));
                    },
                    |b| {
                        let half = cmp(b, BinOp::GeS, z, 0.5);
                        b.if_(l(half), |b| b.assign(ih, Expr::Op(i32c(2))));
                    },
                );
            },
        );
        let over = i(b, BinOp::GtS, ih, 0);
        b.if_(l(over), |b| {
            // q > 0.5: n + 1, and 1 - q.
            iset(b, n, BinOp::Add, l(n), i32c(1));
            let carry = ivar(b, i32c(0));
            let k = ivar(b, i32c(0));
            b.loop_(|b| {
                let done = i(b, BinOp::GeS, k, jz);
                b.emit(Inst::BrIf(l(done), 1));
                let j = m.get_i(b, IQ_ARR, l(k));
                let none = b.un(UnOp::Eqz, ValTy::I32, l(carry));
                b.if_else(
                    l(none),
                    |b| {
                        b.if_(l(j), |b| {
                            b.assign(carry, Expr::Op(i32c(1)));
                            let v = b.bin32(BinOp::Sub, i32c(0x100_0000), l(j));
                            m.put_i(b, IQ_ARR, l(k), l(v));
                        });
                    },
                    |b| {
                        let v = b.bin32(BinOp::Sub, i32c(0xff_ffff), l(j));
                        m.put_i(b, IQ_ARR, l(k), l(v));
                    },
                );
                iset(b, k, BinOp::Add, l(k), i32c(1));
                b.emit(Inst::Br(0));
            });
            // Rare case: chance is 1 in 12.
            for (q, mask) in [(1, 0x7f_ffff), (2, 0x3f_ffff)] {
                let is = i(b, BinOp::Eq, q0, q);
                b.if_(l(is), |b| {
                    let it = m.get_i(b, IQ_ARR, l(top));
                    let v = b.bin32(BinOp::And, l(it), i32c(mask));
                    m.put_i(b, IQ_ARR, l(top), l(v));
                });
            }
            let two = i(b, BinOp::Eq, ih, 2);
            b.if_(l(two), |b| {
                set(b, z, 1.0 - z);
                b.if_(l(carry), |b| {
                    let s = scalbn(b, 1.0, l(q0));
                    set(b, z, z - s);
                });
            });
        });
        // Check if recomputation is needed.
        let zero = cmp(b, BinOp::Eq, z, 0.0);
        b.if_(l(zero), |b| {
            let j = ivar(b, i32c(0));
            let k = ivar(b, l(top));
            b.loop_(|b| {
                let done = i(b, BinOp::LtS, k, JK);
                b.emit(Inst::BrIf(l(done), 1));
                let it = m.get_i(b, IQ_ARR, l(k));
                iset(b, j, BinOp::Or, l(j), l(it));
                iset(b, k, BinOp::Sub, l(k), i32c(1));
                b.emit(Inst::Br(0));
            });
            let need = b.un(UnOp::Eqz, ValTy::I32, l(j));
            b.if_(l(need), |b| {
                // k = the number of terms needed.
                let k = ivar(b, i32c(1));
                b.loop_(|b| {
                    let at = b.bin32(BinOp::Sub, i32c(JK), l(k));
                    let it = m.get_i(b, IQ_ARR, l(at));
                    b.emit(Inst::BrIf(l(it), 1));
                    iset(b, k, BinOp::Add, l(k), i32c(1));
                    b.emit(Inst::Br(0));
                });
                // Add q[jz+1] to q[jz+k].
                let at = i(b, BinOp::Add, jz, 1);
                let end = b.bin32(BinOp::Add, l(jz), l(k));
                b.loop_(|b| {
                    let done = b.bin32(BinOp::GtS, l(at), l(end));
                    b.emit(Inst::BrIf(l(done), 1));
                    let t = b.bin32(BinOp::Add, l(jv), l(at));
                    let t = m.get_i(b, IPIO2_ARR, l(t));
                    let t = of_int(b, l(t));
                    let fi = b.bin32(BinOp::Add, l(jx), l(at));
                    m.put_f(b, F_ARR, l(fi), t);
                    dot(b, at);
                    iset(b, at, BinOp::Add, l(at), i32c(1));
                    b.emit(Inst::Br(0));
                });
                iset(b, jz, BinOp::Add, l(jz), l(k));
                // continue 'recompute: out of two `if`s to the loop.
                b.emit(Inst::Br(2));
            });
        });
        b.emit(Inst::Br(1));
    });

    // Chop off zero terms.
    let zero = cmp(b, BinOp::Eq, z, 0.0);
    b.if_else(
        l(zero),
        |b| {
            iset(b, jz, BinOp::Sub, l(jz), i32c(1));
            iset(b, q0, BinOp::Sub, l(q0), i32c(24));
            b.loop_(|b| {
                let it = m.get_i(b, IQ_ARR, l(jz));
                b.emit(Inst::BrIf(l(it), 1));
                iset(b, jz, BinOp::Sub, l(jz), i32c(1));
                iset(b, q0, BinOp::Sub, l(q0), i32c(24));
                b.emit(Inst::Br(0));
            });
        },
        |b| {
            // Break z into 24-bit pieces if necessary.
            let nq = b.bin32(BinOp::Sub, i32c(0), l(q0));
            let s = scalbn(b, z, l(nq));
            set(b, z, s);
            let big = cmp(b, BinOp::GeS, z, X1P24);
            b.if_else(
                l(big),
                |b| {
                    let t = to_int(b, X1P_24 * z);
                    let t = of_int(b, l(t));
                    set(b, fw, t);
                    let piece = to_int(b, z - X1P24 * fw);
                    m.put_i(b, IQ_ARR, l(jz), l(piece));
                    iset(b, jz, BinOp::Add, l(jz), i32c(1));
                    iset(b, q0, BinOp::Add, l(q0), i32c(24));
                    let top = to_int(b, fw);
                    m.put_i(b, IQ_ARR, l(jz), l(top));
                },
                |b| {
                    let piece = to_int(b, z);
                    m.put_i(b, IQ_ARR, l(jz), l(piece));
                },
            );
        },
    );

    // Convert the integer "bit" chunks to floating-point values.
    let s = scalbn(b, 1.0, l(q0));
    set(b, fw, s);
    let k = ivar(b, l(jz));
    b.loop_(|b| {
        let done = i(b, BinOp::LtS, k, 0);
        b.emit(Inst::BrIf(l(done), 1));
        let it = m.get_i(b, IQ_ARR, l(k));
        let it = of_int(b, l(it));
        m.put_f(b, Q_ARR, l(k), fw * it);
        set(b, fw, fw * X1P_24);
        iset(b, k, BinOp::Sub, l(k), i32c(1));
        b.emit(Inst::Br(0));
    });
    // Compute PIo2[0,...,jp]*q[jz,...,0].
    b.assign(k, Expr::Op(l(jz)));
    b.loop_(|b| {
        let done = i(b, BinOp::LtS, k, 0);
        b.emit(Inst::BrIf(l(done), 1));
        set(b, fw, 0.0);
        let most = b.bin32(BinOp::Sub, l(jz), l(k));
        let p = ivar(b, i32c(0));
        b.loop_(|b| {
            let past = i(b, BinOp::GtS, p, JK);
            b.emit(Inst::BrIf(l(past), 1));
            let past = b.bin32(BinOp::GtS, l(p), l(most));
            b.emit(Inst::BrIf(l(past), 1));
            let pk = m.get_f(b, PIO2_ARR, l(p));
            let at = b.bin32(BinOp::Add, l(k), l(p));
            let qk = m.get_f(b, Q_ARR, l(at));
            set(b, fw, fw + pk * qk);
            iset(b, p, BinOp::Add, l(p), i32c(1));
            b.emit(Inst::Br(0));
        });
        m.put_f(b, FQ_ARR, l(most), fw);
        iset(b, k, BinOp::Sub, l(k), i32c(1));
        b.emit(Inst::Br(0));
    });
    // Compress fq[] into y[] (prec 1).
    set(b, fw, 0.0);
    b.assign(k, Expr::Op(l(jz)));
    b.loop_(|b| {
        let done = i(b, BinOp::LtS, k, 0);
        b.emit(Inst::BrIf(l(done), 1));
        let v = m.get_f(b, FQ_ARR, l(k));
        set(b, fw, fw + v);
        iset(b, k, BinOp::Sub, l(k), i32c(1));
        b.emit(Inst::Br(0));
    });
    let y0 = var(b, fw);
    let fq0 = m.get_f(b, FQ_ARR, i32c(0));
    set(b, fw, fq0 - fw);
    b.assign(k, Expr::Op(i32c(1)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GtS, l(k), l(jz));
        b.emit(Inst::BrIf(l(done), 1));
        let v = m.get_f(b, FQ_ARR, l(k));
        set(b, fw, fw + v);
        iset(b, k, BinOp::Add, l(k), i32c(1));
        b.emit(Inst::Br(0));
    });
    let y1 = var(b, fw);
    // y = -y when ih is set; rem_pio2_large's n & 7; then rem_pio2's sign.
    b.if_(l(ih), |b| {
        set(b, y0, -y0);
        set(b, y1, -y1);
    });
    let n7 = i(b, BinOp::And, n, 7);
    let sign = super::bits_shr(b, l(x), 63);
    b.if_(l(sign), |b| {
        let neg = b.bin32(BinOp::Sub, i32c(0), l(n7));
        let (a, c) = (f(b, -y0), f(b, -y1));
        b.ret(vec![l(neg), l(a.0), l(c.0)]);
    });
    b.ret(vec![l(n7), l(y0.0), l(y1.0)]);
    fb.finish()
}
