//! A block's code on the engine (rung 11, stage 5): its properties through
//! `block-values` [B2, E1], `near` through `world-edit.count-near` [B6, E4], and
//! items given by the delivery rule, `amounts.receive` [B7, E5].
//!
//! A block's run is about one cell. The block handler system fills the cell's
//! record before the run's code, and points the global [`Glue::cell_global`]
//! at it; the record lasts the call, as the heap does:
//!
//! | Offset | What | Type |
//! |---|---|---|
//! | [`CELL_SPACE_HIGH`] | the world space's high half | `u64` |
//! | [`CELL_SPACE_LOW`] | its low half | `u64` |
//! | [`CELL_X`], [`CELL_Y`], [`CELL_Z`] | the position | `s32` each |
//! | [`CELL_VALUE`] | the cell's value, as the run has it | `u32` |
//! | [`CELL_TYPE`] | the block's type, its asset id under `manifold:block` | `u32` |
//!
//! A write to a property sets the cell and the record's value, so the run reads
//! back what it wrote.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Expr, Function, Inst, MemTy, Module, Operand, UnOp, ValTy};

use crate::glue::{Glue, fill};
use crate::glue_ext::{CallWords, FAIL_HERE, Gives};

pub const CELL_SPACE_HIGH: u32 = 0;
pub const CELL_SPACE_LOW: u32 = 8;
pub const CELL_X: u32 = 16;
pub const CELL_Y: u32 = 20;
pub const CELL_Z: u32 = 24;
pub const CELL_VALUE: u32 = 28;
pub const CELL_TYPE: u32 = 32;
/// The record's size in bytes.
pub const CELL_SIZE: u32 = 36;

/// `(kind, len, within) -> bool`: whether a block of the kind is within `within`
/// blocks of the run's cell along each axis, the cell left out [B6].
pub const NEAR: &str = "patina.block.near";
/// `(player's five values, the stack's four)`: the stack to the player by the
/// delivery rule [B7].
pub const RECEIVE: &str = "patina.player.receive";

/// The registry a block's type is an asset id in.
const BLOCK_REGISTRY: &str = "manifold:block";

/// The function that reads (`write` false) or sets property `name`, a bool or a
/// whole number.
pub fn prop_fn(name: &str, boolean: bool, write: bool) -> String {
    let op = if write { "set" } else { "get" };
    format!("patina.block.{op}.{}.{name}", kind_word(boolean))
}

/// The function that finds property `name`'s slot and its lowest value, once for
/// each block type.
fn slot_fn(name: &str, boolean: bool) -> String {
    format!("patina.block.slot.{}.{name}", kind_word(boolean))
}

fn kind_word(boolean: bool) -> &'static str {
    if boolean { "bool" } else { "int" }
}

impl Glue<'_> {
    /// The global that holds the address of the run's cell record (0 outside a
    /// block's run), made the first time a block's code needs it.
    pub(crate) fn cell_global(&self, m: &mut Module) -> patina_ir::GlobalId {
        *self.cell.borrow_mut().get_or_insert_with(|| m.global(0))
    }

    fn values_if(&self) -> String {
        format!("manifold:world/block-values@{}", self.resolved.version)
    }

    fn edit_if(&self) -> String {
        format!("manifold:world/world-edit@{}", self.resolved.version)
    }

    /// One `block-values` call: `args`, then the answer's place. A refusal fails
    /// the run in words. Gives the answer's address and where its value is.
    fn value_call(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        func: &str,
        args: Vec<Operand>,
        name: &str,
    ) -> Result<(patina_ir::Local, u32), String> {
        let iface = self.values_if();
        let (callee, sig) = self.import(m, &iface, func)?;
        let ret = self.types.result_of(&iface, func)?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let mut args = args;
        args.push(l(rp));
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        let gone = format!("the game's block definitions no longer give this block `{name}`");
        let past = format!("`{name}` was set past the last value the block's definition gives it");
        self.refuse_saying(
            b,
            m,
            &ret,
            rp,
            &format!("the block's `{name}` was not read or set"),
            &[],
            &[
                ("unknown-value", "the cell holds no block the game knows"),
                ("unknown-type", "the block's type is not one the game declares any more"),
                ("unknown-prop", gone.as_str()),
                ("wrong-type", "the cell holds a block of another type"),
                ("out-of-range", past.as_str()),
                ("unavailable", "the game lends no blocks here"),
            ],
        )?;
        Ok((rp, po))
    }

    /// `slot.<kind>.<name>() -> (slot, lowest)`: property `name`'s slot for the run's
    /// block type, and its lowest value (0 for a bool), asked of the engine once
    /// for each type and kept: a slot holds for the session, the engine resolving
    /// it again when its block table changes (E1). A property the engine now
    /// gives another kind fails the run in words.
    pub(crate) fn prop_slot_fn(
        &self,
        m: &mut Module,
        name: &str,
        boolean: bool,
    ) -> Result<Function, String> {
        let cell = self.cell_global(m);
        // The type the slot was found for (none: -1, no asset id), the slot, the
        // lowest value.
        let (for_ty, slot_g, low_g) = (m.global(-1), m.global(0), m.global(0));
        let iface = self.values_if();
        let ret = self.types.result_of(&iface, "prop-slot")?;
        let (_, ok, _) = self.types.result_payload(&ret)?;
        let info = ok.ok_or("`block-values.prop-slot` gives no slot")?;
        let (slot_off, _) = self.types.field(&info, "slot")?;
        let (kind_off, kind) = self.types.field(&info, "kind")?;
        let kind_po = self.types.variant_payload(&kind)?;
        let want = self.types.case(&kind, if boolean { "boolean" } else { "int" })?;
        let what = if boolean { "true or false" } else { "a whole number" };
        let (changed, changed_len) = Self::text(
            m,
            &format!("the game's block definitions no longer make `{name}` {what}"),
        );
        let (nm, nm_len) = Self::text(m, name);
        let mut b = FnBuilder::new(slot_fn(name, boolean), vec![], vec![ValTy::I32, ValTy::I32]);
        let c = b.set(ValTy::I32, Expr::Op(Operand::Global(cell)));
        let ty = b.load(MemTy::I32, l(c), CELL_TYPE);
        let kept = b.set(ValTy::I32, Expr::Op(Operand::Global(for_ty)));
        let known = b.bin32(BinOp::Eq, l(ty), l(kept));
        b.if_(l(known), |b| {
            let s = b.set(ValTy::I32, Expr::Op(Operand::Global(slot_g)));
            let low = b.set(ValTy::I32, Expr::Op(Operand::Global(low_g)));
            b.ret(vec![l(s), l(low)]);
        });
        let (rp, po) = self.value_call(m, &mut b, "prop-slot", vec![l(ty), nm, nm_len], name)?;
        let k = b.load(MemTy::U8, l(rp), po + kind_off);
        let other = b.bin32(BinOp::Ne, l(k), i32c(want as i32));
        b.if_(l(other), |b| {
            b.call_fn(FAIL_HERE, vec![changed.clone(), changed_len.clone()], &[]);
        });
        let slot = b.load(MemTy::I32, l(rp), po + slot_off);
        let low = if boolean {
            i32c(0)
        } else {
            l(b.load(MemTy::I32, l(rp), po + kind_off + kind_po))
        };
        b.emit(Inst::SetGlobal(for_ty, l(ty)));
        b.emit(Inst::SetGlobal(slot_g, l(slot)));
        b.emit(Inst::SetGlobal(low_g, low.clone()));
        b.ret(vec![l(slot), low]);
        Ok(b.finish())
    }

    /// `get.<kind>.<name>() -> value`: the property's value on the run's cell. A
    /// whole number is its index plus the property's lowest value (an `i64`); a
    /// bool is its index (an `i32`).
    pub(crate) fn prop_get_fn(
        &self,
        m: &mut Module,
        name: &str,
        boolean: bool,
    ) -> Result<Function, String> {
        let cell = self.cell_global(m);
        let out = if boolean { ValTy::I32 } else { ValTy::I64 };
        let mut b = FnBuilder::new(prop_fn(name, boolean, false), vec![], vec![out]);
        let c = b.set(ValTy::I32, Expr::Op(Operand::Global(cell)));
        let value = b.load(MemTy::I32, l(c), CELL_VALUE);
        let found = b.call_fn(&slot_fn(name, boolean), vec![], &[ValTy::I32, ValTy::I32]);
        let (rp, po) = self.value_call(m, &mut b, "prop", vec![l(value), l(found[0])], name)?;
        let index = b.load(MemTy::I32, l(rp), po);
        if boolean {
            b.ret(vec![l(index)]);
        } else {
            let i = b.un(UnOp::ExtendU, ValTy::I32, l(index));
            let low = b.un(UnOp::ExtendS, ValTy::I32, l(found[1]));
            let v = b.bin64(BinOp::Add, l(i), l(low));
            b.ret(vec![l(v)]);
        }
        Ok(b.finish())
    }

    /// `set.<kind>.<name>(value)`: the cell with the property at `value`, every
    /// other property kept (`with-prop`), set as the mod (`world-edit.set-block`)
    /// and drafted, so later runs this tick read it. A value outside the
    /// definition's range, or an edit the engine refuses, fails the run in words.
    /// Setting what the cell already holds is no edit.
    pub(crate) fn prop_set_fn(
        &self,
        m: &mut Module,
        name: &str,
        boolean: bool,
    ) -> Result<Function, String> {
        let cell = self.cell_global(m);
        let given = if boolean { ValTy::I32 } else { ValTy::I64 };
        let (outside, outside_len) = Self::text(
            m,
            &format!("`{name}` was set below the lowest value the block's definition gives it"),
        );
        let edit = self.edit_if();
        let (set_block, sig) = self.import(m, &edit, "set-block")?;
        let ret = self.types.result_of(&edit, "set-block")?;
        let actor = self.types.param_of(&edit, "set-block", "actor")?;
        let mod_self = self.types.case(&actor, "mod-self")?;
        let actor_flat = self.types.flat(&actor)?;
        let mut b = FnBuilder::new(prop_fn(name, boolean, true), vec![given], vec![]);
        let v = b.param(0);
        let c = b.set(ValTy::I32, Expr::Op(Operand::Global(cell)));
        let value = b.load(MemTy::I32, l(c), CELL_VALUE);
        let found = b.call_fn(&slot_fn(name, boolean), vec![], &[ValTy::I32, ValTy::I32]);
        let index = if boolean {
            v
        } else {
            // The index: the value less the lowest. Below the lowest is no index;
            // past the last, the engine says so.
            let low = b.un(UnOp::ExtendS, ValTy::I32, l(found[1]));
            let d = b.bin64(BinOp::Sub, l(v), l(low));
            let below = b.bin64(BinOp::LtS, l(d), i64c(0));
            b.if_(l(below), |b| {
                b.call_fn(FAIL_HERE, vec![outside.clone(), outside_len.clone()], &[]);
            });
            // Past what an index counts is past the last value too.
            let huge = b.bin64(BinOp::GtS, l(d), i64c(i64::from(u32::MAX)));
            let d = b.set(ValTy::I64, Expr::Op(l(d)));
            b.if_(l(huge), |b| b.assign(d, Expr::Op(i64c(i64::from(u32::MAX)))));
            b.un(UnOp::Wrap, ValTy::I64, l(d))
        };
        let (rp, po) =
            self.value_call(m, &mut b, "with-prop", vec![l(value), l(found[0]), l(index)], name)?;
        let new = b.load(MemTy::I32, l(rp), po);
        let same = b.bin32(BinOp::Eq, l(new), l(value));
        b.if_(l(same), |b| b.ret(vec![]));
        let mut args = fill(vec![i32c(mod_self as i32)], &actor_flat);
        args.push(l(b.load(MemTy::I64, l(c), CELL_SPACE_HIGH)));
        args.push(l(b.load(MemTy::I64, l(c), CELL_SPACE_LOW)));
        args.push(l(b.load(MemTy::I32, l(c), CELL_X)));
        args.push(l(b.load(MemTy::I32, l(c), CELL_Y)));
        args.push(l(b.load(MemTy::I32, l(c), CELL_Z)));
        args.push(l(new));
        let ep = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        args.push(l(ep));
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: set_block,
            args,
            results: vec![],
        });
        self.refuse_saying(
            &mut b,
            m,
            &ret,
            ep,
            &format!("the block's `{name}` was not set"),
            &[],
            &EDIT_WORDS,
        )?;
        b.store(MemTy::I32, l(c), CELL_VALUE, l(new));
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`NEAR`]: `count-near` around the run's cell for the kind's type, stopping at
    /// the first. `within` is 1 to 16 (the checker holds it there; a setting the
    /// game changed is said in words).
    pub(crate) fn near_fn(&self, m: &mut Module) -> Result<Function, String> {
        let cell = self.cell_global(m);
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (asset_id, id_sig) = self.import(m, &entity_if, "asset-id")?;
        let id_ret = self.types.result_of(&entity_if, "asset-id")?;
        let (id_po, id_ok, _) = self.types.result_payload(&id_ret)?;
        let (some_po, _) = self
            .types
            .option_payload(&id_ok.ok_or("`entity.asset-id` gives nothing")?)?;
        let edit = self.edit_if();
        let (count_near, sig) = self.import(m, &edit, "count-near")?;
        let ret = self.types.result_of(&edit, "count-near")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let (found_off, _) = self
            .types
            .field(&ok.ok_or("`world-edit.count-near` gives no count")?, "found")?;
        let of = self.types.param_of(&edit, "count-near", "of")?;
        let types_case = self.types.case(&of, "types")?;
        let (reg, reg_len) = Self::text(m, BLOCK_REGISTRY);
        let (far, far_len) = Self::text(m, "`near` looks from 1 to 16 blocks away");
        let (lacks, lacks_len) = Self::text(m, "the game has no block of the type `near` names");
        let mut b = FnBuilder::new(
            NEAR,
            vec![ValTy::I32, ValTy::I32, ValTy::I64],
            vec![ValTy::I32],
        );
        let (key, key_len, within) = (b.param(0), b.param(1), b.param(2));
        let low = b.bin64(BinOp::LtS, l(within), i64c(1));
        let high = b.bin64(BinOp::GtS, l(within), i64c(16));
        let wrong = b.bin32(BinOp::Or, l(low), l(high));
        b.if_(l(wrong), |b| {
            b.call_fn(FAIL_HERE, vec![far.clone(), far_len.clone()], &[]);
        });
        // The kind's type: its asset id.
        let ip = Self::alloc(&mut b, self.types.size(&id_ret).max(16), 8);
        let args = vec![reg, reg_len, l(key), l(key_len), l(ip)];
        self.checked_read(&id_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: asset_id,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &id_ret, ip, "the type `near` names was not looked up")?;
        let some = b.load(MemTy::U8, l(ip), id_po);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(none), |b| {
            b.call_fn(FAIL_HERE, vec![lacks.clone(), lacks_len.clone()], &[]);
        });
        let ty = b.load(MemTy::I32, l(ip), id_po + some_po);
        // `types([ty])`, and any one found is enough.
        let list = Self::alloc(&mut b, 4, 4);
        b.store(MemTy::I32, l(list), 0, l(ty));
        let c = b.set(ValTy::I32, Expr::Op(Operand::Global(cell)));
        let radius = b.un(UnOp::Wrap, ValTy::I64, l(within));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![
            l(b.load(MemTy::I64, l(c), CELL_SPACE_HIGH)),
            l(b.load(MemTy::I64, l(c), CELL_SPACE_LOW)),
            l(b.load(MemTy::I32, l(c), CELL_X)),
            l(b.load(MemTy::I32, l(c), CELL_Y)),
            l(b.load(MemTy::I32, l(c), CELL_Z)),
            l(radius),
            i32c(types_case as i32),
            l(list),
            i32c(1),
            i32c(1),
            l(rp),
        ];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: count_near,
            args,
            results: vec![],
        });
        self.refuse_saying(
            &mut b,
            m,
            &ret,
            rp,
            "`near` was not answered",
            &[],
            &EDIT_WORDS,
        )?;
        let found = b.load(MemTy::I32, l(rp), po + found_off);
        let any = b.bin32(BinOp::Ne, l(found), i32c(0));
        b.ret(vec![l(any)]);
        Ok(b.finish())
    }

    /// [`RECEIVE`]: `amounts.receive` of the held stack to the player's lasting id.
    /// It never fails for room; a stack of nothing gives nothing.
    pub(crate) fn receive_fn(&self, m: &mut Module) -> Result<Function, String> {
        let mut params = vec![ValTy::I64; 5];
        params.extend([ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64]);
        let mut b = FnBuilder::new(RECEIVE, params, vec![]);
        let (hi, lo, held) = (b.param(1), b.param(2), b.param(5));
        let nothing = b.un(UnOp::Eqz, ValTy::I32, l(held));
        b.if_(l(nothing), |b| b.ret(vec![]));
        let words = CallWords {
            not_permitted: Some(
                "the player's bag doesn't let this mod put items in it (its layout's access list)",
            ),
            ..CallWords::default()
        };
        self.amount_call_with(
            m,
            &mut b,
            "receive",
            vec![l(held), l(hi), l(lo)],
            Gives::Nothing,
            false,
            &words,
        )?;
        b.ret(vec![]);
        Ok(b.finish())
    }
}

/// How a block edit's refusals are said (`edit-error`); `protected` and
/// `not-permitted` carry the engine's own words after these.
const EDIT_WORDS: [(&str, &str); 7] = [
    ("unloaded", "the block's chunk is not loaded"),
    ("protected", "a protection covers the block"),
    ("busy", "another run changed the block this tick"),
    (
        "not-permitted",
        "the mod has no permission for it (`[permissions] uses` in mod.toml)",
    ),
    ("unknown-space", "the block's world is not open"),
    ("invalid-value", "the game has no such block"),
    ("actor-unknown", "the player is not connected"),
];
