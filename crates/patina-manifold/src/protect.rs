//! Protected areas [TIER-2 A7]: `world.protect(area, unless: "node", reason: "…",
//! until_restart: false)` and `world.unprotect(area)` over the engine's
//! `manifold:world/protections`.
//!
//! The engine keeps one set of protections for each mod and replaces it whole
//! (`set-protections-bytes`); the glue reads the set (`protections-of-bytes`),
//! edits it and sets it again, in one run. A protection is one area of the run's
//! world: its boxes (a box itself; a sphere's or a column's cells as runs along
//! `z`, merged up `y` where they line up), the node a player needs to edit inside
//! them, the reason shown to one refused (the text's message, as the engine's
//! bytes), and whether it lasts only until the server restarts. Protecting an area already protected replaces its node and reason;
//! unprotecting one that isn't is nothing. A refusal (an undeclared node, too many
//! boxes) fails the run.
//!
//! The engine saves a protection with the world and restores it when the world
//! loads, unless it was set to last only until the server restarts.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::AREA_CELLS;
use patina_ir::{BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy};

use crate::glue::Glue;
use crate::glue_ext::FAIL_HERE;

/// `world.protect(area…, node, len, reason, len, until_restart)`.
pub const PROTECT: &str = "patina.world.protect";
/// `world.unprotect(area…)`.
pub const UNPROTECT: &str = "patina.world.unprotect";

/// Bytes of a `block-box`: two places of three `s32`s.
const BOX: u32 = 24;

impl Glue<'_> {
    fn protections_if(&self) -> String {
        self.iface("manifold:world/protections")
    }

    /// [`PROTECT`] (`unprotect` false) or [`UNPROTECT`] (true).
    pub(crate) fn protect_fn(&self, m: &mut Module, unprotect: bool) -> Result<Function, String> {
        let iface = self.protections_if();
        let (of, of_sig) = self.import(m, &iface, "protections-of-bytes")?;
        let of_ret = self.types.result_of(&iface, "protections-of-bytes")?;
        let entry = self.types.list_element(&of_ret)?;
        let stride = self.types.size(&entry);
        let (volume_at, volume) = self.types.field(&entry, "volume")?;
        let (boxes_at, _) = self.types.field(&entry, "boxes")?;
        let (node_at, _) = self.types.field(&entry, "node")?;
        let (reason_at, _) = self.types.field(&entry, "reason")?;
        let (until_at, _) = self.types.field(&entry, "until-restart")?;
        let world_case = self.types.case(&volume, "world")?;
        let space_at = volume_at + self.types.variant_payload(&volume)?;
        let (set, set_sig) = self.import(m, &iface, "set-protections-bytes")?;
        let set_ret = self.types.result_of(&iface, "set-protections-bytes")?;
        let area = self.area.clone();
        if area.len() < crate::shapes::AREA_VALUES {
            return Err("`Area` is not the prelude's of three shapes".into());
        }
        let (big, big_len) = Self::text(
            m,
            &format!(
                "a sphere or a column is protected {AREA_CELLS} cells of its bounds at most, and this one's hold more"
            ),
        );
        let mut params = area.clone();
        if !unprotect {
            params.extend([ValTy::I32; 5]);
        }
        let name = if unprotect { UNPROTECT } else { PROTECT };
        let mut b = FnBuilder::new(name, params, vec![]);
        let shape: Vec<Local> = (0..area.len()).map(|k| b.param(k)).collect();
        let (hi, lo) = self.run_space(m, &mut b);
        // The area's boxes, in the call's heap.
        let (boxes, count) = area_boxes(&mut b, &shape, (big, big_len))?;
        // The mod's set as it is.
        let rp = Self::alloc(&mut b, 8, 4);
        let args = vec![l(rp)];
        self.checked(&of_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: of,
            args,
            results: vec![],
        });
        let (old, n) = (b.load(MemTy::I32, l(rp), 0), b.load(MemTy::I32, l(rp), 4));
        // The new set: every other protection as it was, then this one.
        let room = b.bin32(BinOp::Add, l(n), i32c(1));
        let bytes = b.bin32(BinOp::Mul, l(room), i32c(stride as i32));
        let list = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(bytes), i32c(8)],
            &[ValTy::I32],
        )[0];
        let kept = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeU, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let off = b.bin32(BinOp::Mul, l(i), i32c(stride as i32));
            let at = b.bin32(BinOp::Add, l(old), l(off));
            let same = same_area(
                b,
                at,
                (volume_at, world_case, space_at, boxes_at),
                (hi, lo),
                (boxes, count),
            );
            let other = b.un(UnOp::Eqz, ValTy::I32, l(same));
            b.if_(l(other), |b| {
                let off = b.bin32(BinOp::Mul, l(kept), i32c(stride as i32));
                let to = b.bin32(BinOp::Add, l(list), l(off));
                b.emit(Inst::Copy {
                    dst: l(to),
                    src: l(at),
                    len: i32c(stride as i32),
                });
                b.assign(kept, Expr::Bin(BinOp::Add, ValTy::I32, l(kept), i32c(1)));
            });
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        if !unprotect {
            let off = b.bin32(BinOp::Mul, l(kept), i32c(stride as i32));
            let at = b.bin32(BinOp::Add, l(list), l(off));
            b.emit(Inst::Zero {
                dst: l(at),
                len: i32c(stride as i32),
            });
            b.store(MemTy::U8, l(at), volume_at, i32c(world_case as i32));
            b.store(MemTy::I64, l(at), space_at, l(hi));
            b.store(MemTy::I64, l(at), space_at + 8, l(lo));
            b.store(MemTy::I32, l(at), boxes_at, l(boxes));
            b.store(MemTy::I32, l(at), boxes_at + 4, l(count));
            let base = area.len();
            b.store(MemTy::I32, l(at), node_at, l(b.param(base)));
            b.store(MemTy::I32, l(at), node_at + 4, l(b.param(base + 1)));
            b.store(MemTy::I32, l(at), reason_at, l(b.param(base + 2)));
            b.store(MemTy::I32, l(at), reason_at + 4, l(b.param(base + 3)));
            let until = b.bin32(BinOp::Ne, l(b.param(base + 4)), i32c(0));
            b.store(MemTy::U8, l(at), until_at, l(until));
            b.assign(kept, Expr::Bin(BinOp::Add, ValTy::I32, l(kept), i32c(1)));
        }
        let rp = Self::alloc(&mut b, self.types.size(&set_ret).max(16), 8);
        let args = vec![l(list), l(kept), l(rp)];
        self.checked_read(&set_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: set,
            args,
            results: vec![],
        });
        self.refuse_saying(
            &mut b,
            m,
            &set_ret,
            rp,
            if unprotect {
                "the area was not unprotected"
            } else {
                "the area was not protected"
            },
            &[],
            &[
                (
                    "unknown-node",
                    "no mod or program declares the node `unless:` names",
                ),
                (
                    "too-many-boxes",
                    "the mod's protections would hold more boxes than the engine keeps for one mod",
                ),
                ("wrong-side", "client code can't protect an area"),
                ("outside-system", "this world keeps no protections"),
            ],
        )?;
        b.ret(vec![]);
        Ok(b.finish())
    }
}

/// Whether the protection at `at` is of the run's world and has exactly the boxes
/// at `boxes` (`count` of them), in order.
fn same_area(
    b: &mut FnBuilder,
    at: Local,
    (volume_at, world_case, space_at, boxes_at): (u32, u32, u32, u32),
    (hi, lo): (Local, Local),
    (boxes, count): (Local, Local),
) -> Local {
    let same = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let case = b.load(MemTy::U8, l(at), volume_at);
    let world = b.bin32(BinOp::Eq, l(case), i32c(world_case as i32));
    b.if_(l(world), |b| {
        let h = b.load(MemTy::I64, l(at), space_at);
        let w = b.load(MemTy::I64, l(at), space_at + 8);
        let sh = b.bin64(BinOp::Eq, l(h), l(hi));
        let sw = b.bin64(BinOp::Eq, l(w), l(lo));
        let here = b.bin32(BinOp::And, l(sh), l(sw));
        let theirs = b.load(MemTy::I32, l(at), boxes_at);
        let k = b.load(MemTy::I32, l(at), boxes_at + 4);
        let sized = b.bin32(BinOp::Eq, l(k), l(count));
        let both = b.bin32(BinOp::And, l(here), l(sized));
        b.if_(l(both), |b| {
            // Word by word: a box is six `s32`s.
            b.assign(same, Expr::Op(i32c(1)));
            let words = b.bin32(BinOp::Mul, l(count), i32c((BOX / 4) as i32));
            let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeU, l(j), l(words));
                b.emit(Inst::BrIf(l(done), 1));
                let off = b.bin32(BinOp::Shl, l(j), i32c(2));
                let x = b.bin32(BinOp::Add, l(theirs), l(off));
                let y = b.bin32(BinOp::Add, l(boxes), l(off));
                let a = b.load(MemTy::I32, l(x), 0);
                let z = b.load(MemTy::I32, l(y), 0);
                let differ = b.bin32(BinOp::Ne, l(a), l(z));
                b.if_(l(differ), |b| {
                    b.assign(same, Expr::Op(i32c(0)));
                    b.emit(Inst::Br(2));
                });
                b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
                b.emit(Inst::Br(0));
            });
        });
    });
    same
}

/// The boxes of area `p` in the call's heap, and how many: a box itself, its
/// corners in order; a sphere's or a column's cells as runs along `z` for each
/// `(x, y)`, a run merged into the one below it when they line up (a column is
/// one box for each `x`). A shape whose bounds hold more than [`AREA_CELLS`]
/// cells fails the run in `big`'s words.
fn area_boxes(
    b: &mut FnBuilder,
    p: &[Local],
    big: (Operand, Operand),
) -> Result<(Local, Local), String> {
    let bounds = crate::shapes::ends(b, p)?;
    let boxy = crate::shapes::is_box(b, p);
    let (boxes, count) = (b.local(ValTy::I32), b.local(ValTy::I32));
    let wrap = |b: &mut FnBuilder, v: Local| b.un(UnOp::Wrap, ValTy::I64, l(v));
    let put = |b: &mut FnBuilder, at: Local, k: u32, v: Local| {
        let v = b.un(UnOp::Wrap, ValTy::I64, l(v));
        b.store(MemTy::I32, l(at), 4 * k, l(v));
    };
    b.if_else(
        l(boxy),
        |b| {
            let at = b.call_fn(
                patina_ir::runtime::ALLOC,
                vec![i32c(BOX as i32), i32c(4)],
                &[ValTy::I32],
            )[0];
            for (k, (lo, hi)) in bounds.iter().enumerate() {
                put(b, at, k as u32, *lo);
                put(b, at, 3 + k as u32, *hi);
            }
            b.assign(boxes, Expr::Op(l(at)));
            b.assign(count, Expr::Op(i32c(1)));
        },
        |b| {
            let mut width = Vec::new();
            let too_big = b.set(ValTy::I32, Expr::Op(i32c(0)));
            for (lo, hi) in &bounds {
                let span = b.bin64(BinOp::Sub, l(*hi), l(*lo));
                let over = b.bin64(BinOp::GeU, l(span), i64c(AREA_CELLS));
                b.assign(
                    too_big,
                    Expr::Bin(BinOp::Or, ValTy::I32, l(too_big), l(over)),
                );
                width.push(b.bin64(BinOp::Add, l(span), i64c(1)));
            }
            let xy = b.bin64(BinOp::Mul, l(width[0]), l(width[1]));
            let n = b.bin64(BinOp::Mul, l(xy), l(width[2]));
            let over = b.bin64(BinOp::LtU, i64c(AREA_CELLS), l(n));
            b.assign(
                too_big,
                Expr::Bin(BinOp::Or, ValTy::I32, l(too_big), l(over)),
            );
            b.if_(l(too_big), |b| {
                b.call_fn(FAIL_HERE, vec![big.0.clone(), big.1.clone()], &[]);
            });
            // At most one run for each (x, y).
            let rows = wrap(b, xy);
            let bytes = b.bin32(BinOp::Mul, l(rows), i32c(BOX as i32));
            let at = b.call_fn(
                patina_ir::runtime::ALLOC,
                vec![l(bytes), i32c(4)],
                &[ValTy::I32],
            )[0];
            b.assign(boxes, Expr::Op(l(at)));
            b.assign(count, Expr::Op(i32c(0)));
            let row = b.set(ValTy::I64, Expr::Op(i64c(0)));
            b.loop_(|b| {
                let done = b.bin64(BinOp::GeS, l(row), l(xy));
                b.emit(Inst::BrIf(l(done), 1));
                // Up `y` within each `x`, so a run lines up with the one before.
                let dy = b.bin64(BinOp::RemU, l(row), l(width[1]));
                let y = b.bin64(BinOp::Add, l(bounds[1].0), l(dy));
                let dx = b.bin64(BinOp::DivU, l(row), l(width[1]));
                let x = b.bin64(BinOp::Add, l(bounds[0].0), l(dx));
                // The run along z: the first and last cell held (a convex shape's
                // cells along a line are one run).
                let (first, last) = (b.local(ValTy::I64), b.local(ValTy::I64));
                let any = b.set(ValTy::I32, Expr::Op(i32c(0)));
                let z = b.set(ValTy::I64, Expr::Op(l(bounds[2].0)));
                b.loop_(|b| {
                    let done = b.bin64(BinOp::GtS, l(z), l(bounds[2].1));
                    b.emit(Inst::BrIf(l(done), 1));
                    let held = crate::shapes::holds(b, p, [x, y, z]);
                    b.if_(l(held), |b| {
                        let fresh = b.un(UnOp::Eqz, ValTy::I32, l(any));
                        b.if_(l(fresh), |b| b.assign(first, Expr::Op(l(z))));
                        b.assign(last, Expr::Op(l(z)));
                        b.assign(any, Expr::Op(i32c(1)));
                    });
                    b.assign(z, Expr::Bin(BinOp::Add, ValTy::I64, l(z), i64c(1)));
                    b.emit(Inst::Br(0));
                });
                b.if_(l(any), |b| {
                    let (x32, y32) = (wrap(b, x), wrap(b, y));
                    let (f32_, l32) = (wrap(b, first), wrap(b, last));
                    // The run below, at the same x and z, grows up to this one.
                    let merged = b.set(ValTy::I32, Expr::Op(i32c(0)));
                    let some = b.bin32(BinOp::Ne, l(count), i32c(0));
                    b.if_(l(some), |b| {
                        let k = b.bin32(BinOp::Sub, l(count), i32c(1));
                        let off = b.bin32(BinOp::Mul, l(k), i32c(BOX as i32));
                        let prev = b.bin32(BinOp::Add, l(boxes), l(off));
                        let px = b.load(MemTy::I32, l(prev), 0);
                        let pz = b.load(MemTy::I32, l(prev), 8);
                        let ptop = b.load(MemTy::I32, l(prev), 16);
                        let pz2 = b.load(MemTy::I32, l(prev), 20);
                        let below = b.bin32(BinOp::Add, l(ptop), i32c(1));
                        let a = b.bin32(BinOp::Eq, l(px), l(x32));
                        let c = b.bin32(BinOp::Eq, l(below), l(y32));
                        let d = b.bin32(BinOp::Eq, l(pz), l(f32_));
                        let e = b.bin32(BinOp::Eq, l(pz2), l(l32));
                        let ac = b.bin32(BinOp::And, l(a), l(c));
                        let de = b.bin32(BinOp::And, l(d), l(e));
                        let lined = b.bin32(BinOp::And, l(ac), l(de));
                        b.if_(l(lined), |b| {
                            b.store(MemTy::I32, l(prev), 16, l(y32));
                            b.assign(merged, Expr::Op(i32c(1)));
                        });
                    });
                    let fresh = b.un(UnOp::Eqz, ValTy::I32, l(merged));
                    b.if_(l(fresh), |b| {
                        let off = b.bin32(BinOp::Mul, l(count), i32c(BOX as i32));
                        let at = b.bin32(BinOp::Add, l(boxes), l(off));
                        for (k, v) in [x32, y32, f32_, x32, y32, l32].into_iter().enumerate() {
                            b.store(MemTy::I32, l(at), 4 * k as u32, l(v));
                        }
                        b.assign(count, Expr::Bin(BinOp::Add, ValTy::I32, l(count), i32c(1)));
                    });
                });
                b.assign(row, Expr::Bin(BinOp::Add, ValTy::I64, l(row), i64c(1)));
                b.emit(Inst::Br(0));
            });
        },
    );
    Ok((boxes, count))
}
