//! `wait world.fill(area, with: @kind)` on the engine's fills (blocks-1 E1, host
//! feature `world_fill`) [B6; world-fill], and the edits that wait as it does
//! [TIER-2 A6]: `wait world.replace(@a, with: @b, in: area)`, either `undo: true`,
//! and `wait edit.revert()`.
//!
//! - [`FILL`] and [`REPLACE`]: the area's values and the blocks', `world-edit.fill`
//!   or, on an engine that has it, `world-edit.edit-area` (a sphere's or a column's
//!   cells as a mask of its bounds, a replace, an undo record) as the run's edits
//!   act (the player who caused the run, else the mod), in the run's world. The
//!   job, or the refusal in words: the wait's `FillError.refused`.
//! - [`REVERT`]: an `Edit`'s job, `world-edit.revert`.
//! - [`FILL_DONE`]: the `FillDone` an edit's end wakes its task with: the count
//!   changed, `refused(words)` or `conflict`.
//!
//! The task pauses on `(job, event_key("World.fill_done"))` through the event waits
//! of lang-core-3 I4c ([`crate::event_waits`]), the job as the lasting id.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::{AREA_CELLS, FILL_DONE};
use patina_ir::{BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy};
use patina_wasm::abi::CoreSig;

use crate::glue::{Glue, fill};
use crate::glue_ext::FAIL_HERE;
use patina_link::codec::{read_varint, read_varint32};

/// `patina.world.fill(area…, key, len) -> (status, job, words, len)`: the engine
/// asked to fill an area with a block, as a `world.fill` acts; -1 and the job, or
/// the `FillError` case and its words [B6; world-fill]. The surface profile names it
/// as `world.fill`'s job (`lowering`), which lowering calls.
pub const FILL: &str = "patina.world.fill";
/// `patina.world.replace(of_key, of_len, to_key, to_len, area…, undo) -> (status, job,
/// words, len)`: as [`FILL`], each cell holding a block of the first type given the
/// second's value [TIER-2 A6].
pub const REPLACE: &str = "patina.world.replace";
/// `patina.edit.revert(changed, id) -> (status, job, words, len)`: an `Edit` undone,
/// as [`FILL`] [TIER-2 A6].
pub const REVERT: &str = "patina.edit.revert";

/// The `FillError` cases, as the prelude numbers them.
const REFUSED: i32 = 0;
const CONFLICT: i32 = 1;

/// `FillOutcome`'s variants, as the engine numbers them.
const COMMITTED: i32 = 0;
const OUTCOME_REFUSED: i32 = 1;

/// What an edit does to each cell it covers.
#[derive(Clone, Copy, PartialEq)]
enum Change {
    /// Every cell gets the block's value.
    Set,
    /// A cell holding a block of the first type gets the second's value.
    Replace,
}

impl Glue<'_> {
    /// [`FILL`]`(area…, key, len, undo) -> (status, job, words, len)`. `area` is the
    /// prelude's `Area`'s flat values: its case, then each case's values. A shape or
    /// an undo the engine can't do, and a refusal, give `refused` and the words.
    pub fn fill_fn(&self, m: &mut Module, area: &[ValTy]) -> Result<Function, String> {
        self.edit_fn(m, area, Change::Set)
    }

    /// [`REPLACE`]`(of_key, of_len, to_key, to_len, area…, undo) -> (status, job,
    /// words, len)`, as [`Self::fill_fn`].
    pub fn replace_fn(&self, m: &mut Module, area: &[ValTy]) -> Result<Function, String> {
        self.edit_fn(m, area, Change::Replace)
    }

    /// Whether the engine edits areas (`world-edit.edit-area`, and `revert`).
    pub fn edits_areas(&self) -> bool {
        self.types.result_of(&self.edit_if(), "edit-area").is_ok()
    }

    fn edit_fn(&self, m: &mut Module, area: &[ValTy], change: Change) -> Result<Function, String> {
        let edit = self.edit_if();
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (asset_id, id_sig) = self.import(m, &entity_if, "asset-id")?;
        let id_ret = self.types.result_of(&entity_if, "asset-id")?;
        let (id_po, id_ok, _) = self.types.result_payload(&id_ret)?;
        let (some_po, _) = self
            .types
            .option_payload(&id_ok.ok_or("`entity.asset-id` gives nothing")?)?;
        let wide = self.edits_areas();
        let func = if wide { "edit-area" } else { "fill" };
        let (call, sig) = self.import(m, &edit, func)?;
        let ret = self.types.result_of(&edit, func)?;
        let actor = self.types.param_of(&edit, func, "actor")?;
        let mod_self = self.types.case(&actor, "mod-self")?;
        let player_case = self.types.case(&actor, "player")?;
        let (lacks, lacks_len) = Self::text(m, "the game has no block of the type an edit names");
        let (narrow, narrow_len) = Self::text(m, "this engine fills only boxes, and keeps no undo");
        let (big, big_len) = Self::text(
            m,
            &format!(
                "an area is edited {AREA_CELLS} cells at most, and this one's bounds hold more"
            ),
        );
        if area.len() < crate::shapes::AREA_VALUES {
            return Err(format!(
                "`Area` is {} values, not the {} of its shapes",
                area.len(),
                crate::shapes::AREA_VALUES
            ));
        }
        let mut params = Vec::new();
        let keys = if change == Change::Replace { 2 } else { 1 };
        let area_at = if change == Change::Replace { 4 } else { 0 };
        if change == Change::Replace {
            params.extend([ValTy::I32; 4]);
            params.extend(area.iter().copied());
        } else {
            params.extend(area.iter().copied());
            params.extend([ValTy::I32; 2]);
        }
        params.push(ValTy::I32);
        let name = if change == Change::Replace {
            REPLACE
        } else {
            FILL
        };
        let mut b = FnBuilder::new(
            name,
            params,
            vec![ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
        );
        let shape: Vec<Local> = (0..area.len()).map(|k| b.param(area_at + k)).collect();
        let key_at = if change == Change::Replace {
            0
        } else {
            area.len()
        };
        let undo = b.param(area_at + area.len() + if change == Change::Replace { 0 } else { 2 });
        // Each block's type, then its default value.
        let mut tys = Vec::new();
        for k in 0..keys {
            let (key, key_len) = (b.param(key_at + 2 * k), b.param(key_at + 2 * k + 1));
            let (reg, reg_len) = Self::text(m, "manifold:block");
            let ip = Self::alloc(&mut b, self.types.size(&id_ret).max(16), 8);
            let args = vec![reg, reg_len, l(key), l(key_len), l(ip)];
            self.checked_read(&id_sig, &args, &b)?;
            b.emit(Inst::Call {
                callee: asset_id.clone(),
                args,
                results: vec![],
            });
            self.refuse_unless_ok(
                &mut b,
                m,
                &id_ret,
                ip,
                "the type an edit names was not looked up",
            )?;
            let some = b.load(MemTy::U8, l(ip), id_po);
            let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
            b.if_(l(none), |b| {
                b.call_fn(FAIL_HERE, vec![lacks.clone(), lacks_len.clone()], &[]);
            });
            tys.push(b.load(MemTy::I32, l(ip), id_po + some_po));
        }
        let to_ty = *tys.last().expect("a block");
        let (vp, vpo) = self.value_call(m, &mut b, "default-value", vec![l(to_ty)], "type")?;
        let value = b.load(MemTy::I32, l(vp), vpo);
        let (hi, lo) = self.run_space(m, &mut b);
        let actor_vals = self.run_actor(m, &mut b, mod_self, player_case);
        // The area's bounds: a box's corners as written, a shape's as a box.
        let bounds = crate::shapes::ends(&mut b, &shape)?;
        let boxy = crate::shapes::is_box(&mut b, &shape);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        if !wide {
            // An engine of boxes alone: a box filled, nothing else.
            let plain = b.un(UnOp::Eqz, ValTy::I32, l(undo));
            let plain = b.bin32(BinOp::And, l(plain), l(boxy));
            let simple = if change == Change::Set {
                plain
            } else {
                b.set(ValTy::I32, Expr::Op(i32c(0)))
            };
            let no = b.un(UnOp::Eqz, ValTy::I32, l(simple));
            b.if_(l(no), |b| {
                b.ret(vec![
                    i32c(REFUSED),
                    i64c(0),
                    narrow.clone(),
                    narrow_len.clone(),
                ]);
            });
            let actor_flat = self.types.flat(&actor)?;
            let [who, peer, ph, pl] = actor_vals;
            let mut args = fill(vec![l(who), l(peer), l(ph), l(pl)], &actor_flat);
            args.extend([l(hi), l(lo)]);
            for (a, _) in &bounds {
                args.push(l(b.un(UnOp::Wrap, ValTy::I64, l(*a))));
            }
            for (_, z) in &bounds {
                args.push(l(b.un(UnOp::Wrap, ValTy::I64, l(*z))));
            }
            args.push(l(value));
            args.push(l(rp));
            self.checked_read(&sig, &args, &b)?;
            b.emit(Inst::Call {
                callee: call,
                args,
                results: vec![],
            });
        } else {
            let mask = self.area_mask(&mut b, &shape, &bounds, boxy, (big, big_len))?;
            let of_ty = (change == Change::Replace).then(|| tys[0]);
            self.edit_area_call(
                &mut b,
                &sig,
                call,
                actor_vals,
                (hi, lo),
                &bounds,
                (of_ty, value),
                mask,
                undo,
                rp,
                (mod_self, player_case),
            )?;
        }
        self.edit_answer(&mut b, m, &ret, rp)?;
        Ok(b.finish())
    }

    /// The mask of a shape's cells in its bounds, one bit a cell, `x` fastest, then
    /// `y`, then `z`, as `edit-area` takes it; none (0) for a box. Bounds of more
    /// than [`AREA_CELLS`] cells are refused in `big`'s words.
    fn area_mask(
        &self,
        b: &mut FnBuilder,
        shape: &[Local],
        bounds: &[(Local, Local)],
        boxy: Local,
        big: (Operand, Operand),
    ) -> Result<(Local, Local), String> {
        let (mask, bytes) = (b.local(ValTy::I32), b.local(ValTy::I32));
        b.assign(mask, Expr::Op(i32c(0)));
        b.assign(bytes, Expr::Op(i32c(0)));
        let shaped = b.un(UnOp::Eqz, ValTy::I32, l(boxy));
        b.if_(l(shaped), |b| {
            let mut width = Vec::new();
            let too_big = b.set(ValTy::I32, Expr::Op(i32c(0)));
            for (lo, hi) in bounds {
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
                b.ret(vec![i32c(REFUSED), i64c(0), big.0.clone(), big.1.clone()]);
            });
            let n32 = b.un(UnOp::Wrap, ValTy::I64, l(n));
            let seven = b.bin32(BinOp::Add, l(n32), i32c(7));
            b.assign(bytes, Expr::Bin(BinOp::ShrU, ValTy::I32, l(seven), i32c(3)));
            let at = b.call_fn(
                patina_ir::runtime::ALLOC,
                vec![l(bytes), i32c(8)],
                &[ValTy::I32],
            )[0];
            b.assign(mask, Expr::Op(l(at)));
            b.emit(Inst::Zero {
                dst: l(mask),
                len: l(bytes),
            });
            let i = b.set(ValTy::I64, Expr::Op(i64c(0)));
            b.loop_(|b| {
                let done = b.bin64(BinOp::GeS, l(i), l(n));
                b.emit(Inst::BrIf(l(done), 1));
                let along = |b: &mut FnBuilder, v: Local, w: Local, lo: Local| {
                    let off = b.bin64(BinOp::RemU, l(v), l(w));
                    b.bin64(BinOp::Add, l(lo), l(off))
                };
                let x = along(b, i, width[0], bounds[0].0);
                let rest = b.bin64(BinOp::DivU, l(i), l(width[0]));
                let y = along(b, rest, width[1], bounds[1].0);
                let up = b.bin64(BinOp::DivU, l(i), l(xy));
                let z = b.bin64(BinOp::Add, l(bounds[2].0), l(up));
                let held = crate::shapes::holds(b, shape, [x, y, z]);
                b.if_(l(held), |b| {
                    let i32_ = b.un(UnOp::Wrap, ValTy::I64, l(i));
                    let byte = b.bin32(BinOp::ShrU, l(i32_), i32c(3));
                    let addr = b.bin32(BinOp::Add, l(mask), l(byte));
                    let bit = b.bin32(BinOp::And, l(i32_), i32c(7));
                    let one = b.bin32(BinOp::Shl, i32c(1), l(bit));
                    let was = b.load(MemTy::U8, l(addr), 0);
                    let now = b.bin32(BinOp::Or, l(was), l(one));
                    b.store(MemTy::U8, l(addr), 0, l(now));
                });
                b.assign(i, Expr::Bin(BinOp::Add, ValTy::I64, l(i), i64c(1)));
                b.emit(Inst::Br(0));
            });
        });
        Ok((mask, bytes))
    }

    /// `world-edit.edit-area`, its arguments in memory as its parameters are laid
    /// out: the actor, the world, the bounds, the change (`set(value)`, or
    /// `replace({ of: types([of]), to: value })`), the mask (none when its address
    /// is 0) and the undo.
    #[allow(clippy::too_many_arguments)]
    fn edit_area_call(
        &self,
        b: &mut FnBuilder,
        sig: &CoreSig,
        call: patina_ir::Callee,
        actor_vals: [Local; 4],
        space: (Local, Local),
        bounds: &[(Local, Local)],
        (of_ty, value): (Option<Local>, Local),
        (mask, bytes): (Local, Local),
        undo: Local,
        rp: Local,
        (mod_self, player_case): (u32, u32),
    ) -> Result<(), String> {
        if !sig.indirect_params || sig.params != [ValTy::I32, ValTy::I32] {
            return Err(
                "world-edit.edit-area no longer takes its arguments in memory: update the Manifold backend"
                    .into(),
            );
        }
        let edit = self.edit_if();
        let param = |name: &str| self.types.param_of(&edit, "edit-area", name);
        let ps = [
            param("actor")?,
            param("space")?,
            param("from")?,
            param("to")?,
            param("change")?,
            param("mask")?,
            param("undo")?,
        ];
        let at = self.types.layouts.offsets(ps.iter());
        let size = (at[6] + self.types.size(&ps[6])).next_multiple_of(8);
        let args = Self::alloc(b, size, 8);
        b.emit(Inst::Zero {
            dst: l(args),
            len: i32c(size as i32),
        });
        // The actor: the player who caused the run, else the mod.
        let [who, peer, ph, pl] = actor_vals;
        let actor = &ps[0];
        let payload = at[0] + self.types.variant_payload(actor)?;
        let player_ref = self
            .types
            .cases(actor)?
            .into_iter()
            .find(|(n, _)| n == "player")
            .and_then(|(_, t)| t)
            .ok_or("`actor.player` carries nothing")?;
        let (peer_at, _) = self.types.field(&player_ref, "peer")?;
        let (id_at, id) = self.types.field(&player_ref, "id")?;
        let (high_at, _) = self.types.field(&id, "high")?;
        let (low_at, _) = self.types.field(&id, "low")?;
        b.store(MemTy::U8, l(args), at[0], l(who));
        let is_player = b.bin32(BinOp::Eq, l(who), i32c(player_case as i32));
        b.if_(l(is_player), |b| {
            b.store(MemTy::I64, l(args), payload + peer_at, l(peer));
            b.store(MemTy::I64, l(args), payload + id_at + high_at, l(ph));
            b.store(MemTy::I64, l(args), payload + id_at + low_at, l(pl));
        });
        let _ = mod_self;
        // The world.
        let (sh, _) = self.types.field(&ps[1], "high")?;
        let (sl, _) = self.types.field(&ps[1], "low")?;
        b.store(MemTy::I64, l(args), at[1] + sh, l(space.0));
        b.store(MemTy::I64, l(args), at[1] + sl, l(space.1));
        // The bounds, smaller corner first.
        for (k, axis) in ["x", "y", "z"].iter().enumerate() {
            let (fa, _) = self.types.field(&ps[2], axis)?;
            let (ta, _) = self.types.field(&ps[3], axis)?;
            let lo = b.un(UnOp::Wrap, ValTy::I64, l(bounds[k].0));
            let hi = b.un(UnOp::Wrap, ValTy::I64, l(bounds[k].1));
            b.store(MemTy::I32, l(args), at[2] + fa, l(lo));
            b.store(MemTy::I32, l(args), at[3] + ta, l(hi));
        }
        // The change.
        let change = &ps[4];
        let change_at = at[4] + self.types.variant_payload(change)?;
        match of_ty {
            None => {
                let set = self.types.case(change, "set")?;
                b.store(MemTy::U8, l(args), at[4], i32c(set as i32));
                b.store(MemTy::I32, l(args), change_at, l(value));
            }
            Some(of) => {
                let replace = self.types.case(change, "replace")?;
                let rec = self
                    .types
                    .cases(change)?
                    .into_iter()
                    .find(|(n, _)| n == "replace")
                    .and_then(|(_, t)| t)
                    .ok_or("`area-change.replace` carries nothing")?;
                let (of_at, matcher) = self.types.field(&rec, "of")?;
                let (to_at, _) = self.types.field(&rec, "to")?;
                let types_case = self.types.case(&matcher, "types")?;
                let list_at = of_at + self.types.variant_payload(&matcher)?;
                // A list of one type, in the call's heap.
                let one = Self::alloc(b, 4, 4);
                b.store(MemTy::I32, l(one), 0, l(of));
                b.store(MemTy::U8, l(args), at[4], i32c(replace as i32));
                b.store(
                    MemTy::U8,
                    l(args),
                    change_at + of_at,
                    i32c(types_case as i32),
                );
                b.store(MemTy::I32, l(args), change_at + list_at, l(one));
                b.store(MemTy::I32, l(args), change_at + list_at + 4, i32c(1));
                b.store(MemTy::I32, l(args), change_at + to_at, l(value));
            }
        }
        // The mask, when there is one.
        let (some_at, _) = self.types.option_payload(&ps[5])?;
        b.if_(l(mask), |b| {
            b.store(MemTy::U8, l(args), at[5], i32c(1));
            b.store(MemTy::I32, l(args), at[5] + some_at, l(mask));
            b.store(MemTy::I32, l(args), at[5] + some_at + 4, l(bytes));
        });
        b.store(MemTy::U8, l(args), at[6], l(undo));
        b.emit(Inst::Call {
            callee: call,
            args: vec![l(args), l(rp)],
            results: vec![],
        });
        Ok(())
    }

    /// [`REVERT`]`(changed, id) -> (status, job, words, len)`: `world-edit.revert`
    /// of the edit's job, as the run's edits act, in the run's world. An engine
    /// that keeps no undo refuses in words.
    pub fn revert_fn(&self, m: &mut Module) -> Result<Function, String> {
        let mut b = FnBuilder::new(
            REVERT,
            vec![ValTy::I64, ValTy::I64],
            vec![ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
        );
        let job = b.param(1);
        if !self.edits_areas() {
            let (narrow, narrow_len) = Self::text(m, "this engine keeps no undo");
            b.ret(vec![i32c(REFUSED), i64c(0), narrow, narrow_len]);
            return Ok(b.finish());
        }
        let edit = self.edit_if();
        let (revert, sig) = self.import(m, &edit, "revert")?;
        let ret = self.types.result_of(&edit, "revert")?;
        let actor = self.types.param_of(&edit, "revert", "actor")?;
        let mod_self = self.types.case(&actor, "mod-self")?;
        let player_case = self.types.case(&actor, "player")?;
        let actor_flat = self.types.flat(&actor)?;
        let (hi, lo) = self.run_space(m, &mut b);
        let [who, peer, ph, pl] = self.run_actor(m, &mut b, mod_self, player_case);
        let mut args = fill(vec![l(who), l(peer), l(ph), l(pl)], &actor_flat);
        args.extend([l(hi), l(lo), l(job)]);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        args.push(l(rp));
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: revert,
            args,
            results: vec![],
        });
        self.edit_answer(&mut b, m, &ret, rp)?;
        Ok(b.finish())
    }

    /// An edit's answer at `rp`: its job, or the refusal in words (`protected` its
    /// protection's own; the others what they are, then the engine's code or node).
    fn edit_answer(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        ret: &wit_parser::Type,
        rp: Local,
    ) -> Result<(), String> {
        let (po, _, err) = self.types.result_payload(ret)?;
        let err = err.ok_or("`world-edit` gives no error")?;
        let words_at = po + self.types.variant_payload(&err)?;
        let cases = self.types.cases(&err)?;
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| {
            let c = b.load(MemTy::U8, l(rp), po);
            for (i, (name, carries)) in cases.iter().enumerate() {
                let is = b.bin32(BinOp::Eq, l(c), i32c(i as i32));
                let text = carries.as_ref().is_some_and(|t| self.types.is_string(t));
                let named = Self::text(m, name);
                b.if_(l(is), |b| {
                    let (p, n) = if text {
                        let p = b.load(MemTy::I32, l(rp), words_at);
                        let n = b.load(MemTy::I32, l(rp), words_at + 4);
                        if name == "protected" {
                            (l(p), l(n))
                        } else {
                            let (s, sn) = Self::text(m, &format!("{name}: "));
                            let (jp, jn) = join(b, (s, sn), (l(p), l(n)));
                            (l(jp), l(jn))
                        }
                    } else {
                        named.clone()
                    };
                    b.ret(vec![i32c(REFUSED), i64c(0), p, n]);
                });
            }
            b.ret(vec![i32c(REFUSED), i64c(0), named_other(m), i32c(5)]);
        });
        let job = b.load(MemTy::I64, l(rp), po);
        b.ret(vec![i32c(-1), l(job), i32c(0), i32c(0)]);
        Ok(())
    }

    /// [`FILL_DONE`]`(ptr, len) -> (status, changed, words, len)`: a `FillDone {
    /// job, tick, outcome }` read: `Committed { changed }` the count, `Refused(r)`
    /// `refused(r)`, `Conflict` `conflict`.
    pub fn fill_done_fn(&self) -> Function {
        let mut b = FnBuilder::new(
            FILL_DONE,
            vec![ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
        );
        let p = b.set(ValTy::I32, Expr::Op(l(b.param(0))));
        read_varint(&mut b, p);
        read_varint(&mut b, p);
        let outcome = read_varint32(&mut b, p);
        let is = b.bin32(BinOp::Eq, l(outcome), i32c(COMMITTED));
        b.if_(l(is), |b| {
            let changed = read_varint(b, p);
            b.ret(vec![i32c(-1), l(changed), i32c(0), i32c(0)]);
        });
        let is = b.bin32(BinOp::Eq, l(outcome), i32c(OUTCOME_REFUSED));
        b.if_(l(is), |b| {
            let n = read_varint32(b, p);
            b.ret(vec![i32c(REFUSED), i64c(0), l(p), l(n)]);
        });
        b.ret(vec![i32c(CONFLICT), i64c(0), i32c(0), i32c(0)]);
        b.finish()
    }
}

/// The words for an engine case this compiler doesn't know: `other`.
fn named_other(m: &mut Module) -> Operand {
    Operand::Data(m.data(b"other".to_vec()))
}

/// Two texts one after the other, in the call's heap.
fn join(b: &mut FnBuilder, a: (Operand, Operand), z: (Operand, Operand)) -> (Local, Local) {
    let n = b.bin32(BinOp::Add, a.1.clone(), z.1.clone());
    let at = b.call_fn(
        patina_ir::runtime::ALLOC,
        vec![l(n), i32c(1)],
        &[ValTy::I32],
    )[0];
    b.emit(Inst::Copy {
        dst: l(at),
        src: a.0,
        len: a.1.clone(),
    });
    let rest = b.bin32(BinOp::Add, l(at), a.1);
    b.emit(Inst::Copy {
        dst: l(rest),
        src: z.0,
        len: z.1,
    });
    (at, n)
}
