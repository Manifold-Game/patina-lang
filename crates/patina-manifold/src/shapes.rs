//! An area's shape in glue [TIER-2 A6]: its bounds on each axis and whether it
//! holds a cell, written as the compiled code works them out
//! (`patina_ir::lower`'s `area_ends` and `area_holds`), so a read or a fill over
//! an area takes the cells `area.contains` and `area.cells` say it holds.
//!
//! `p` is the area's flat values: its case, a box's corners, a sphere's centre and
//! radius, a column's base, radius and height ([`AREA_AT`]). A radius is taken
//! from 0 to [`AREA_REACH`], a height from 1.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::{AREA_AT, AREA_COLUMN, AREA_REACH, AREA_SPHERE};
use patina_ir::{BinOp, Expr, Local, UnOp, ValTy};

/// How many flat values an area is.
pub const AREA_VALUES: usize = 16;

/// `v` held from `lo` to `hi`.
fn clamp(b: &mut FnBuilder, v: Local, lo: i64, hi: i64) -> Local {
    let out = b.set(ValTy::I64, Expr::Op(l(v)));
    let under = b.bin64(BinOp::LtS, l(out), i64c(lo));
    b.if_(l(under), |b| b.assign(out, Expr::Op(i64c(lo))));
    let over = b.bin64(BinOp::GtS, l(out), i64c(hi));
    b.if_(l(over), |b| b.assign(out, Expr::Op(i64c(hi))));
    out
}

/// A sphere's radius, a column's radius and a column's height, as the shapes take
/// them.
fn sizes(b: &mut FnBuilder, p: &[Local]) -> (Local, Local, Local) {
    let sphere = clamp(b, p[AREA_AT[1] + 3], 0, AREA_REACH);
    let column = clamp(b, p[AREA_AT[2] + 3], 0, AREA_REACH);
    let height = clamp(b, p[AREA_AT[2] + 4], 1, AREA_REACH);
    (sphere, column, height)
}

/// Whether `p` is shape `case`.
fn is(b: &mut FnBuilder, p: &[Local], case: i32) -> Local {
    b.bin32(BinOp::Eq, l(p[0]), i32c(case))
}

/// Area `p`'s bounds: on each axis, the smaller end and the larger.
pub fn ends(b: &mut FnBuilder, p: &[Local]) -> Result<Vec<(Local, Local)>, String> {
    if p.len() < AREA_VALUES {
        return Err(format!(
            "`Area` is {} values, not the {AREA_VALUES} of its three shapes",
            p.len()
        ));
    }
    let (radius, around, height) = sizes(b, p);
    let (sphere, column) = (is(b, p, AREA_SPHERE), is(b, p, AREA_COLUMN));
    let mut out = Vec::new();
    for k in 0..3 {
        let (f, t) = (p[1 + k], p[4 + k]);
        let lo = b.local(ValTy::I64);
        let hi = b.local(ValTy::I64);
        // A box: its corners, whichever was written first.
        let le = b.bin64(BinOp::LeS, l(f), l(t));
        b.if_else(
            l(le),
            |b| {
                b.assign(lo, Expr::Op(l(f)));
                b.assign(hi, Expr::Op(l(t)));
            },
            |b| {
                b.assign(lo, Expr::Op(l(t)));
                b.assign(hi, Expr::Op(l(f)));
            },
        );
        let c = p[AREA_AT[1] + k];
        b.if_(l(sphere), |b| {
            b.assign(lo, Expr::Bin(BinOp::Sub, ValTy::I64, l(c), l(radius)));
            b.assign(hi, Expr::Bin(BinOp::Add, ValTy::I64, l(c), l(radius)));
        });
        let base = p[AREA_AT[2] + k];
        b.if_(l(column), |b| {
            if k == 1 {
                b.assign(lo, Expr::Op(l(base)));
                let top = b.bin64(BinOp::Add, l(base), l(height));
                b.assign(hi, Expr::Bin(BinOp::Sub, ValTy::I64, l(top), i64c(1)));
            } else {
                b.assign(lo, Expr::Bin(BinOp::Sub, ValTy::I64, l(base), l(around)));
                b.assign(hi, Expr::Bin(BinOp::Add, ValTy::I64, l(base), l(around)));
            }
        });
        out.push((lo, hi));
    }
    Ok(out)
}

/// Whether area `p` holds the cell `(x, y, z)`, a cell within its bounds: a box
/// holds each; a sphere, those no further from its centre than its radius; a
/// column, those no further from its axis.
pub fn holds(b: &mut FnBuilder, p: &[Local], at: [Local; 3]) -> Local {
    let (radius, around, _) = sizes(b, p);
    let (sphere, column) = (is(b, p, AREA_SPHERE), is(b, p, AREA_COLUMN));
    let held = b.set(ValTy::I32, Expr::Op(i32c(1)));
    // Within the bounds each offset is at most `AREA_REACH`: the squares can't wrap.
    let square = |b: &mut FnBuilder, k: usize, centre: usize| {
        let d = b.bin64(BinOp::Sub, l(at[k]), l(p[centre + k]));
        b.bin64(BinOp::Mul, l(d), l(d))
    };
    b.if_(l(sphere), |b| {
        let mut sum = b.set(ValTy::I64, Expr::Op(i64c(0)));
        for k in 0..3 {
            let d2 = square(b, k, AREA_AT[1]);
            sum = b.bin64(BinOp::Add, l(sum), l(d2));
        }
        let r2 = b.bin64(BinOp::Mul, l(radius), l(radius));
        b.assign(held, Expr::Bin(BinOp::LeS, ValTy::I64, l(sum), l(r2)));
    });
    b.if_(l(column), |b| {
        let dx = square(b, 0, AREA_AT[2]);
        let dz = square(b, 2, AREA_AT[2]);
        let sum = b.bin64(BinOp::Add, l(dx), l(dz));
        let r2 = b.bin64(BinOp::Mul, l(around), l(around));
        b.assign(held, Expr::Bin(BinOp::LeS, ValTy::I64, l(sum), l(r2)));
    });
    held
}

/// Whether area `p` is a box: a fill of one needs no mask.
pub fn is_box(b: &mut FnBuilder, p: &[Local]) -> Local {
    b.un(UnOp::Eqz, ValTy::I32, l(p[0]))
}
