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
//! | [`CELL_BY`] | 1 when a player caused the run (a use), else 0 | `u32` |
//! | [`CELL_PEER`], [`CELL_PLAYER_HIGH`], [`CELL_PLAYER_LOW`] | that player's connection and durable id | `u64` each |
//! | [`CELL_BROKEN`] | 1 in the `on broken` of the block that stood there, else 0 | `u32` |
//!
//! A write to a property sets the cell and the record's value, so the run reads
//! back what it wrote. `world.set_block` in a run a player caused acts as that
//! player; in any other, as the mod [B6].
//!
//! Whom a run's edits act as is the run's player record, whose address the global
//! [`Glue::actor_global`] holds (0 in a run nobody caused): [`ACTOR_PEER`],
//! [`ACTOR_HIGH`] and [`ACTOR_LOW`], the player's connection and durable id. A block's
//! handler sets it from the player its event names, a request's from its sender,
//! a use's from its user, and a resumed call from the player its stack keeps
//! ([`crate::tasks`]); each puts back what it held after its run.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::flat;
use patina_ir::{BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy};

use crate::glue::{Glue, fill};
use crate::glue_ext::{CallWords, FAIL_HERE, Gives};
use patina_link::codec::{VARINT_WRITE, read_varint, read_varint32};

/// The platform node a mod lists under `[permissions] uses` to change a block's
/// properties: a block whose properties aren't its type's defaults needs it, and the
/// engine refuses the write without it. The build says so first (P0445, FL C09).
pub const BUILD_STATE: &str = "build.state";
/// `(handle)`: the entity `world` and `realm` are of in this run, kept for
/// [`Glue::run_space`] [O8; reach].
pub const HERE_SET: &str = "patina.host.here.set";
/// `() -> (high, low)`: the world the run's entity is in, `(0, 0)` for the default
/// world; one function for every place that reads the run's world [O8; reach].
pub const HERE_SPACE: &str = "patina.host.here.space";

pub const CELL_SPACE_HIGH: u32 = 0;
pub const CELL_SPACE_LOW: u32 = 8;
pub const CELL_X: u32 = 16;
pub const CELL_Y: u32 = 20;
pub const CELL_Z: u32 = 24;
pub const CELL_VALUE: u32 = 28;
pub const CELL_TYPE: u32 = 32;
pub const CELL_BY: u32 = 36;
pub const CELL_PEER: u32 = 40;
pub const CELL_PLAYER_HIGH: u32 = 48;
pub const CELL_PLAYER_LOW: u32 = 56;
/// The record's size in bytes.
/// 1 when the run is the `on broken` of the block that broke there: its items and
/// coins are what that block held, which the engine keeps for this run [B3].
pub const CELL_BROKEN: u32 = 64;
pub const CELL_SIZE: u32 = 72;

/// The run's player record: their connection (0 when they have left since a call
/// that keeps them paused), and their durable id's two halves [B6].
pub const ACTOR_PEER: u32 = 0;
pub const ACTOR_HIGH: u32 = 8;
pub const ACTOR_LOW: u32 = 16;
pub const ACTOR_SIZE: u32 = 24;

/// A component a block needs, kept on its cell in a block component of the mod's
/// (`data/block_components/`) [B3; blocks-1b]: its place in the run's frame table,
/// its part's codec, the block component's key, and the part's starting bytes (what
/// a cell with no record holds).
pub struct HeldNeed {
    pub index: u16,
    pub name: String,
    pub decode: String,
    pub encode: String,
    pub key: String,
    pub default: Vec<u8>,
    /// Whether the cell keeps a record of it: a component holding only coins has
    /// none (they are in the engine's cells on the block), and its frame starts
    /// empty [B3].
    pub record: bool,
}

/// The names of the codecs of the part a block's cell keeps of a component it
/// needs, when that part isn't the component's own (its coins left out, its maps
/// of items or coins last) [B3].
pub fn held_codec_names(key_ns: &str, part: &crate::decls::Part) -> (String, String) {
    (
        format!("{}#block", crate::glue::decode_name(key_ns, part)),
        format!("{}#block", crate::glue::encode_name(key_ns, part)),
    )
}

/// `(kind, len, within) -> bool`: whether a block of the kind is within `within`
/// blocks of the run's cell along each axis, the cell left out [B6].
pub const NEAR: &str = "patina.block.near";
/// `(player's five values, the stack's four)`: the stack to the player by the
/// delivery rule [B7].
pub const RECEIVE: &str = "patina.player.receive";

/// `(key, len, public, values, len)`: `raise` on the run's cell, the event's
/// values as bytes (none: an empty list) [E8].
pub const EMIT_BLOCK: &str = "patina.block.emit";
/// `(function, site, layout, frame, len) -> task`: `start` in a block's code, a
/// task owned by the run's cell [E6].
pub const BLOCK_SPAWN: &str = "patina.block.spawn";

/// `(space, space, x, y, z, type) -> before`: the run's cell entered, its value
/// read through this tick's drafts; what the cell global held before.
pub const ENTER_CELL: &str = "patina.block.enter";

/// The registry a block's type is an asset id in.
const BLOCK_REGISTRY: &str = "manifold:block";

/// The function the host runs for another mod's call of an offered function on
/// a cell of one of the mod's block types.
pub fn block_entry_name(qualified: &str) -> String {
    format!("patina.block_offer.{qualified}")
}

/// The id a block type's offers are declared under: `block_offer_id(key)`, the
/// type id of `<key>#block` [E7].
pub fn block_offer_id(key: &str) -> u64 {
    crate::decls::type_id(&format!("{key}#block"))
}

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

    /// How this mod's block edits' refusals are said: [`ACTING_EDIT_WORDS`] when its
    /// code acts as the run's player, so a refusal may be the player's, else
    /// [`EDIT_WORDS`]; a mod that never acts pays for no word of it [B6; rung 12].
    pub(crate) fn edit_words(&self, m: &Module) -> &'static [(&'static str, &'static str)] {
        if self.acts || edits_as_player(self.fills, m) {
            &ACTING_EDIT_WORDS
        } else {
            &EDIT_WORDS
        }
    }

    /// The global that holds the address of the run's player record (0 in a run
    /// nobody caused) [B6].
    pub(crate) fn actor_global(&self, m: &mut Module) -> patina_ir::GlobalId {
        *self.actor.borrow_mut().get_or_insert_with(|| m.global(0))
    }

    /// The run's player made `(peer, high, low)` when `has` (else nobody), in a mod
    /// whose code acts as the run's player: what it was before, for
    /// [`Glue::restore_run_player`] [B6].
    pub(crate) fn set_run_player(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        has: Operand,
        who: [Operand; 3],
    ) -> Option<Local> {
        if !self.acts {
            return None;
        }
        let g = self.actor_global(m);
        Some(Self::run_player_to(g, b, has, who))
    }

    /// [`Glue::set_run_player`] with the global made: what it held before.
    pub(crate) fn run_player_to(
        g: patina_ir::GlobalId,
        b: &mut FnBuilder,
        has: Operand,
        who: [Operand; 3],
    ) -> Local {
        let before = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        let rec = Self::alloc(b, ACTOR_SIZE, 8);
        for (at, v) in [ACTOR_PEER, ACTOR_HIGH, ACTOR_LOW].into_iter().zip(who) {
            b.store(MemTy::I64, l(rec), at, v);
        }
        let to = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.if_(has, |b| b.assign(to, Expr::Op(l(rec))));
        b.emit(Inst::SetGlobal(g, l(to)));
        before
    }

    /// The run's player put back as it was before [`Glue::set_run_player`].
    pub(crate) fn restore_run_player(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        before: Option<Local>,
    ) {
        if let Some(before) = before {
            let g = self.actor_global(m);
            b.emit(Inst::SetGlobal(g, l(before)));
        }
    }

    /// The globals that hold the entity `world` and `realm` were last used of
    /// ([`Glue::here`]), its handle's low and high halves, made the first time it
    /// is set or read [O8; reach].
    pub(crate) fn here_global(&self, m: &mut Module) -> (patina_ir::GlobalId, patina_ir::GlobalId) {
        *self
            .here
            .borrow_mut()
            .get_or_insert_with(|| (m.global(0), m.global(0)))
    }

    /// [`HERE_SET`]: the handle kept, in its two halves [O8; reach].
    pub(crate) fn here_set_fn(&self, m: &mut Module) -> Function {
        let (lo, hi) = self.here_global(m);
        let mut b = FnBuilder::new(HERE_SET, vec![ValTy::I64], vec![]);
        let h = b.param(0);
        let low = b.un(UnOp::Wrap, ValTy::I64, l(h));
        let up = b.bin64(BinOp::ShrU, l(h), i64c(32));
        let high = b.un(UnOp::Wrap, ValTy::I64, l(up));
        b.emit(Inst::SetGlobal(lo, l(low)));
        b.emit(Inst::SetGlobal(hi, l(high)));
        b.finish()
    }

    fn values_if(&self) -> String {
        format!("manifold:world/block-values@{}", self.resolved.version)
    }

    pub(crate) fn edit_if(&self) -> String {
        format!("manifold:world/world-edit@{}", self.resolved.version)
    }

    /// One `block-values` call: `args`, then the answer's place. A refusal fails
    /// the run in words. Gives the answer's address and where its value is.
    pub(crate) fn value_call(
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
                (
                    "unknown-type",
                    "the block's type is not one the game declares any more",
                ),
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
        let want = self
            .types
            .case(&kind, if boolean { "boolean" } else { "int" })?;
        let what = if boolean {
            "true or false"
        } else {
            "a whole number"
        };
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
            b.if_(l(huge), |b| {
                b.assign(d, Expr::Op(i64c(i64::from(u32::MAX))))
            });
            b.un(UnOp::Wrap, ValTy::I64, l(d))
        };
        let (rp, po) = self.value_call(
            m,
            &mut b,
            "with-prop",
            vec![l(value), l(found[0]), l(index)],
            name,
        )?;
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
        let words = self.edit_words(m);
        self.refuse_saying(
            &mut b,
            m,
            &ret,
            ep,
            &format!("the block's `{name}` was not set"),
            &[],
            words,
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
        let (found_off, _) = self.types.field(
            &ok.ok_or("`world-edit.count-near` gives no count")?,
            "found",
        )?;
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
        self.refuse_unless_ok(
            &mut b,
            m,
            &id_ret,
            ip,
            "the type `near` names was not looked up",
        )?;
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
        let words = self.edit_words(m);
        self.refuse_saying(&mut b, m, &ret, rp, "`near` was not answered", &[], words)?;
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

    /// The run's cell: a record for `cell` (its world's two halves and its place)
    /// holding block type `ty`, its value read through this tick's drafts, and the
    /// cell global pointed at it. Gives what the global held before, for a nested
    /// run to put back.
    pub(crate) fn enter_cell(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        cell: [Local; 5],
        ty: Operand,
    ) -> Result<Local, String> {
        if m.function(ENTER_CELL).is_none() {
            let f = self.enter_cell_fn(m)?;
            m.functions.push(f);
        }
        let mut args: Vec<Operand> = cell.iter().map(|c| l(*c)).collect();
        args.push(ty);
        Ok(b.call_fn(ENTER_CELL, args, &[ValTy::I32])[0])
    }

    /// [`ENTER_CELL`].
    fn enter_cell_fn(&self, m: &mut Module) -> Result<Function, String> {
        let mut builder = FnBuilder::new(
            ENTER_CELL,
            vec![
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
            ],
            vec![ValTy::I32],
        );
        let b = &mut builder;
        let [hi, lo, x, y, z] = [b.param(0), b.param(1), b.param(2), b.param(3), b.param(4)];
        let ty = l(b.param(5));
        let g = self.cell_global(m);
        let before = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        let edit = self.edit_if();
        let (block_at, sig) = self.import(m, &edit, "block-at")?;
        let ret = self.types.result_of(&edit, "block-at")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let args = vec![l(hi), l(lo), l(x), l(y), l(z), l(rp)];
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: block_at,
            args,
            results: vec![],
        });
        let words = self.edit_words(m);
        self.refuse_saying(b, m, &ret, rp, "the block's cell was not read", &[], words)?;
        let rec = Self::alloc(b, CELL_SIZE.next_multiple_of(8), 8);
        b.store(MemTy::I64, l(rec), CELL_SPACE_HIGH, l(hi));
        b.store(MemTy::I64, l(rec), CELL_SPACE_LOW, l(lo));
        b.store(MemTy::I32, l(rec), CELL_X, l(x));
        b.store(MemTy::I32, l(rec), CELL_Y, l(y));
        b.store(MemTy::I32, l(rec), CELL_Z, l(z));
        let value = b.load(MemTy::I32, l(rp), po);
        b.store(MemTy::I32, l(rec), CELL_VALUE, l(value));
        b.store(MemTy::I32, l(rec), CELL_TYPE, ty);
        b.store(MemTy::I32, l(rec), CELL_BY, i32c(0));
        b.store(MemTy::I32, l(rec), CELL_BROKEN, i32c(0));
        b.emit(Inst::SetGlobal(g, l(rec)));
        b.ret(vec![l(before)]);
        Ok(builder.finish())
    }

    /// The function the host runs for another mod's call of `o` on a cell of the
    /// block type that offers it [X3, E7]: `(bundle, space, space, x, y, z, type,
    /// args, len) -> (bytes, len)`. It runs inside the caller's run, so what it
    /// sets on its cell is drafted under that run; the cell is its `block`.
    pub fn block_offer_entry(
        &self,
        m: &mut Module,
        o: &crate::offers::Offered<'_>,
        prelude: &patina_sema::HostPrelude,
        frames: &[crate::glue::Frame<'_>],
    ) -> Result<Function, String> {
        let tf = &prelude.traits[o.trait_id as usize].fns[o.method];
        let mut b = FnBuilder::new(
            block_entry_name(&o.func.qualified),
            vec![
                ValTy::I32,
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
            ],
            vec![ValTy::I32, ValTy::I32],
        );
        let bundle = b.param(0);
        let cell = [b.param(1), b.param(2), b.param(3), b.param(4), b.param(5)];
        let (ty, args) = (b.param(6), b.param(7));
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        self.no_timer_runs(&mut b);
        let before = self.enter_cell(m, &mut b, cell, l(ty))?;
        let subject = cell_subject(&mut b, cell);
        // A block's code has no frames and no entity: its subject stands for the
        // cell where one is needed (`random`).
        let p = b.set(ValTy::I32, Expr::Op(l(args)));
        let ctx = self.block_ctx(m, &mut b, frames, o.component)?;
        let mut call_args = vec![ctx, i64c(0), l(subject)];
        for (_, ty) in &tf.params {
            let outs: Vec<Local> = flat(*ty).into_iter().map(|t| b.local(t)).collect();
            patina_link::wire::decode(&mut b, *ty, &outs, &mut 0, p);
            call_args.extend(outs.into_iter().map(l));
        }
        let r = b.call_fn(
            &o.func.qualified,
            call_args,
            &patina_ir::lower::flat_result(tf.ret, tf.fails),
        );
        let g = self.cell_global(m);
        b.emit(Inst::SetGlobal(g, l(before)));
        // A function that can fail answers its error's value, its length marked
        // ([`crate::xcalls::FAILED_BIT`]): the export says `failed`, and the host
        // undoes what the call staged [crossmod-1; trait-remainders].
        let reply = crate::xcalls::answer_bytes(&mut b, tf.ret, tf.fails, &r);
        b.ret(reply.to_vec());
        Ok(b.finish())
    }

    /// The function the host runs for another mod's call of `o`, a glue mod's offer
    /// for a dependency's block type, on a cell of that type [X3, E7; the owner's
    /// decision, 2026-12-05]: `(bundle, space, space, x, y, z, type, args, len) ->
    /// (bytes, len)`, as [`Self::block_offer_entry`]'s. The block is the dependency's,
    /// so the glue reads none of its state: its function is handed the block as a
    /// search finds it (`self`: its type's offer id and its cell), and has no
    /// frames.
    pub fn glue_block_offer_entry(
        &self,
        o: &crate::offers::Offered<'_>,
        prelude: &patina_sema::HostPrelude,
    ) -> Result<Function, String> {
        let tf = &prelude.traits[o.trait_id as usize].fns[o.method];
        let key = o.comp.glue_for.as_ref().and_then(|g| g.block.as_ref());
        let key = key.ok_or_else(|| format!("`{}` names no block type's key", o.comp.name))?;
        let mut b = FnBuilder::new(
            block_entry_name(&o.func.qualified),
            vec![
                ValTy::I32,
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
            ],
            vec![ValTy::I32, ValTy::I32],
        );
        let bundle = b.param(0);
        let cell = [b.param(1), b.param(2), b.param(3), b.param(4), b.param(5)];
        let args = b.param(7);
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        self.no_timer_runs(&mut b);
        let subject = cell_subject(&mut b, cell);
        // The block as a search finds it: its type's offer id, its world's two
        // halves, x and y in one value, z and the mark that it is a cell in the last.
        let [hi, lo, x, y, z] = cell;
        let x = b.un(UnOp::ExtendU, ValTy::I32, l(x));
        let y = b.un(UnOp::ExtendU, ValTy::I32, l(y));
        let y = b.bin64(BinOp::Shl, l(y), i64c(32));
        let xy = b.bin64(BinOp::Or, l(x), l(y));
        let z = b.un(UnOp::ExtendU, ValTy::I32, l(z));
        let zc = b.bin64(BinOp::Or, l(z), i64c(1 << 32));
        let offer = block_offer_id(key) as i64;
        let p = b.set(ValTy::I32, Expr::Op(l(args)));
        // No frame table, no entity: the glue holds nothing of its own on the block.
        let mut call_args = vec![
            i32c(0),
            i64c(0),
            l(subject),
            i64c(offer),
            l(hi),
            l(lo),
            l(xy),
            l(zc),
        ];
        for (_, ty) in &tf.params {
            let outs: Vec<Local> = flat(*ty).into_iter().map(|t| b.local(t)).collect();
            patina_link::wire::decode(&mut b, *ty, &outs, &mut 0, p);
            call_args.extend(outs.into_iter().map(l));
        }
        let r = b.call_fn(
            &o.func.qualified,
            call_args,
            &patina_ir::lower::flat_result(tf.ret, tf.fails),
        );
        let reply = crate::xcalls::answer_bytes(&mut b, tf.ret, tf.fails, &r);
        b.ret(reply.to_vec());
        Ok(b.finish())
    }

    /// `manifold:ecs/plugin-block-calls#call-on-block`: another mod's call of a
    /// function one of the mod's block types offers, on a cell of that type,
    /// by the function's id [E7]. `offered`: each id and its entry
    /// ([`Self::block_offer_entry`]). `fails`: whether one of them can fail, its
    /// answer's length then marked ([`crate::xcalls::FAILED_BIT`]); a mod whose
    /// block functions can't fail reads no mark.
    pub fn block_calls_export(
        &self,
        m: &mut Module,
        offered: &[(u64, String)],
        fails: bool,
    ) -> Result<(), String> {
        let v = &self.resolved.version;
        let iface = format!("manifold:ecs/plugin-block-calls@{v}");
        let sig = patina_wasm::abi::export_sig(self.types.resolve, &iface, "call-on-block")?;
        // The bundle; the caller's mod and depth; the cell's world, place and type;
        // the function; the arguments.
        let want = [
            ValTy::I32,
            ValTy::I32,
            ValTy::I32,
            ValTy::I32,
            ValTy::I64,
            ValTy::I64,
            ValTy::I32,
            ValTy::I32,
            ValTy::I32,
            ValTy::I32,
            ValTy::I64,
            ValTy::I32,
            ValTy::I32,
        ];
        if sig.params != want {
            return Err(format!(
                "plugin-block-calls.call-on-block takes {:?} here, not what this compiler knows",
                sig.params
            ));
        }
        let mut b = FnBuilder::new(
            "patina.export.block_call",
            sig.params.clone(),
            sig.results.clone(),
        );
        let handle = b.param(0);
        let cell = [b.param(4), b.param(5), b.param(6), b.param(7), b.param(8)];
        let (ty, function, args, len) = (b.param(9), b.param(10), b.param(11), b.param(12));
        let out = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let out_len = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let found = b.set(ValTy::I32, Expr::Op(i32c(1)));
        b.block_(|b| {
            for (id, entry) in offered {
                let is = b.bin64(BinOp::Eq, l(function), i64c(*id as i64));
                b.if_(l(is), |b| {
                    let mut a = vec![l(handle)];
                    a.extend(cell.iter().map(|c| l(*c)));
                    a.extend([l(ty), l(args), l(len)]);
                    let r = b.call_fn(entry, a, &[ValTy::I32, ValTy::I32]);
                    b.assign(out, Expr::Op(l(r[0])));
                    b.assign(out_len, Expr::Op(l(r[1])));
                    b.emit(Inst::Br(1));
                });
            }
            // No arm was the function's.
            b.assign(found, Expr::Op(i32c(0)));
        });
        // The bundle is lent for the call: give the borrow back before returning.
        let drop = patina_ir::Import {
            module: format!("manifold:ecs/resource-bundle@{v}"),
            name: "[resource-drop]resource-bundle-handle".into(),
            params: vec![ValTy::I32],
            results: vec![],
        };
        m.import(drop.clone());
        b.emit(Inst::Call {
            callee: patina_ir::Callee::Import {
                module: drop.module,
                name: drop.name,
            },
            args: vec![l(handle)],
            results: vec![],
        });
        // reply: returned(list<u8>) | failed(list<u8>): an unknown function fails,
        // and so does one whose answer's length is marked
        // ([`crate::xcalls::FAILED_BIT`]), with its error's bytes.
        let rp = Self::answer_area(m, 16);
        let unknown = b.un(UnOp::Eqz, ValTy::I32, l(found));
        let (failed, len) = if fails {
            let marked = b.bin32(BinOp::LtS, l(out_len), i32c(0));
            (
                b.bin32(BinOp::Or, l(unknown), l(marked)),
                b.bin32(BinOp::And, l(out_len), i32c(i32::MAX)),
            )
        } else {
            (unknown, out_len)
        };
        b.store(MemTy::U8, rp.clone(), 0, l(failed));
        b.store(MemTy::I32, rp.clone(), 4, l(out));
        b.store(MemTy::I32, rp.clone(), 8, l(len));
        b.ret(vec![rp]);
        let name = sig.module.clone();
        let f = b.finish();
        m.exports.push(patina_ir::Export {
            name: name.clone(),
            func: f.name.clone(),
        });
        m.exports.push(patina_ir::Export {
            name: format!("cabi_post_{name}"),
            func: crate::glue::POST.into(),
        });
        m.functions.push(f);
        Ok(())
    }

    /// [`EMIT_BLOCK`]: `messages.raise-on-block` on the run's cell [E8].
    pub fn emit_block_fn(&self, m: &mut Module) -> Result<Function, String> {
        let cell = self.cell_global(m);
        let iface = format!("manifold:entity/messages@{}", self.resolved.version);
        let (callee, sig) = self.import(m, &iface, "raise-on-block")?;
        let ret = self.types.result_of(&iface, "raise-on-block")?;
        let mut b = FnBuilder::new(EMIT_BLOCK, vec![ValTy::I32; 5], vec![]);
        let (key, key_len, public, values, values_len) =
            (b.param(0), b.param(1), b.param(2), b.param(3), b.param(4));
        let c = b.set(ValTy::I32, Expr::Op(Operand::Global(cell)));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![
            l(b.load(MemTy::I64, l(c), CELL_SPACE_HIGH)),
            l(b.load(MemTy::I64, l(c), CELL_SPACE_LOW)),
            l(b.load(MemTy::I32, l(c), CELL_X)),
            l(b.load(MemTy::I32, l(c), CELL_Y)),
            l(b.load(MemTy::I32, l(c), CELL_Z)),
            l(key),
            l(key_len),
            l(values),
            l(values_len),
            l(public),
            l(rp),
        ];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the event was not raised")?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`BLOCK_SPAWN`]: `tasks.start-on-block` for the run's cell [E6], a
    /// `BlockTaskSpawn`: the cell (its world's 16 bytes, high half first and each
    /// half big-endian; its place; its type), then the stack of one frame, the
    /// function waiting at its start. A start the engine refuses (the chunk holds
    /// all the paused calls it keeps) fails the run in its words.
    pub fn block_spawn_fn(&self, m: &mut Module) -> Result<Function, String> {
        let cell = self.cell_global(m);
        let iface = format!("manifold:core/tasks@{}", self.resolved.version);
        let (start, sig) = self.import(m, &iface, "start-on-block")?;
        let ret = self.types.result_of(&iface, "start-on-block")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let mut b = FnBuilder::new(
            BLOCK_SPAWN,
            vec![ValTy::I32, ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I64],
        );
        let (fid, site, layout, ptr, len) =
            (b.param(0), b.param(1), b.param(2), b.param(3), b.param(4));
        let c = b.set(ValTy::I32, Expr::Op(Operand::Global(cell)));
        let room = b.bin32(BinOp::Add, l(len), i32c(96 + self.player_frame_room()));
        let buf = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(room), i32c(1)],
            &[ValTy::I32],
        )[0];
        let p = b.set(ValTy::I32, Expr::Op(l(buf)));
        for (half, at) in [(CELL_SPACE_HIGH, 0u32), (CELL_SPACE_LOW, 8)] {
            let v = b.load(MemTy::I64, l(c), half);
            for i in 0..8u32 {
                let shifted = b.bin64(BinOp::ShrU, l(v), i64c(i64::from(56 - 8 * i)));
                let byte = b.un(UnOp::Wrap, ValTy::I64, l(shifted));
                b.store(MemTy::U8, l(p), at + i, l(byte));
            }
        }
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(16)));
        for at in [CELL_X, CELL_Y, CELL_Z] {
            let x = b.load(MemTy::I32, l(c), at);
            let wide = b.un(UnOp::ExtendS, ValTy::I32, l(x));
            patina_link::codec::write_zigzag(&mut b, p, wide);
        }
        let w = |b: &mut FnBuilder, v: Operand| {
            let next = b.call_fn(VARINT_WRITE, vec![l(p), v], &[ValTy::I32])[0];
            b.assign(p, Expr::Op(l(next)));
        };
        let ty = b.load(MemTy::I32, l(c), CELL_TYPE);
        let ty = b.un(UnOp::ExtendU, ValTy::I32, l(ty));
        w(&mut b, l(ty));
        // The stack: one frame (function, site, layout, the frame's bytes), the
        // run's player kept at its bottom [B6].
        self.stack_head(m, &mut b, p, 1);
        for v in [fid, site] {
            let wide = b.un(UnOp::ExtendU, ValTy::I32, l(v));
            w(&mut b, l(wide));
        }
        w(&mut b, l(layout));
        let n = b.un(UnOp::ExtendU, ValTy::I32, l(len));
        w(&mut b, l(n));
        b.emit(Inst::Copy {
            dst: l(p),
            src: l(ptr),
            len: l(len),
        });
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(len)));
        let total = b.bin32(BinOp::Sub, l(p), l(buf));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(buf), l(total), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: start,
            args,
            results: vec![],
        });
        self.refuse_saying(
            &mut b,
            m,
            &ret,
            rp,
            "the call could not be started",
            &[],
            &[],
        )?;
        let id = b.load(MemTy::I64, l(rp), po);
        b.ret(vec![l(id)]);
        Ok(b.finish())
    }
}

/// The hash that stands for a cell where a run needs a subject (`random`'s): of
/// its world and its place.
pub(crate) fn cell_subject(b: &mut FnBuilder, cell: [Local; 5]) -> Local {
    const MIX: [u64; 4] = [
        0x9E37_79B9_7F4A_7C15,
        0xBF58_476D_1CE4_E5B9,
        0x94D0_49BB_1331_11EB,
        0xD6E8_FEB8_6659_FD93,
    ];
    let [hi, lo, x, y, z] = cell;
    let h = b.set(ValTy::I64, Expr::Op(l(hi)));
    let mut parts = vec![lo];
    for v in [x, y, z] {
        parts.push(b.un(UnOp::ExtendS, ValTy::I32, l(v)));
    }
    for (v, k) in parts.into_iter().zip(MIX) {
        let mixed = b.bin64(BinOp::Mul, l(v), i64c(k as i64));
        b.assign(h, Expr::Bin(BinOp::Xor, ValTy::I64, l(h), l(mixed)));
    }
    h
}

/// A cell's world and place in a postcard `BlockOwner` at `p` (advancing it):
/// the world's two halves, the place's three numbers. The type follows.
pub(crate) fn read_owner_cell(b: &mut FnBuilder, p: Local) -> [Local; 5] {
    let hi = crate::requests::read_be64(b, p);
    let lo = crate::requests::read_be64(b, p);
    let mut place = [hi; 3];
    for v in &mut place {
        // zigzag: (u >> 1) ^ -(u & 1)
        let u = patina_link::codec::read_varint(b, p);
        let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
        let bit = b.bin64(BinOp::And, l(u), i64c(1));
        let neg = b.bin64(BinOp::Sub, i64c(0), l(bit));
        let x = b.bin64(BinOp::Xor, l(half), l(neg));
        *v = b.un(UnOp::Wrap, ValTy::I64, l(x));
    }
    [hi, lo, place[0], place[1], place[2]]
}

/// How a block edit's refusals are said (`edit-error`); `protected` and
/// `not-permitted` carry the engine's own words after these. These are a mod's
/// whose code never acts as the run's player; [`ACTING_EDIT_WORDS`] one's whose
/// code does ([`Glue::edit_words`]) [B6].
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

/// [`EDIT_WORDS`] in a mod whose code acts as the run's player
/// ([`edits_as_player`]), whose refusals may be the player's: only such a mod
/// carries these longer words [B6; rung 12].
const ACTING_EDIT_WORDS: [(&str, &str); 7] = [
    EDIT_WORDS[0],
    EDIT_WORDS[1],
    EDIT_WORDS[2],
    (
        "not-permitted",
        "the mod, or the player whose run it acts as, has no permission for it (the mod's `[permissions] uses` in mod.toml, or the player's own)",
    ),
    EDIT_WORDS[4],
    EDIT_WORDS[5],
    EDIT_WORDS[6],
];

/// Whether a mod's code edits as the run's player (`set_block`, `break_block`,
/// `can_edit`, or a fill or revert): what [`Glue::acts`] says, read from the
/// module's code once its host calls are lowered [B6].
pub(crate) fn edits_as_player(fills: bool, m: &Module) -> bool {
    fills
        || [SET_BLOCK, BREAK_BLOCK, CAN_EDIT].iter().any(|name| {
            m.functions
                .iter()
                .any(|f| patina_link::scan::calls(&f.body, name))
        })
}

/// `() -> (x, y, z)`: where the run's block is [B6].
pub const POSITION: &str = "patina.block.position";
/// `(x, y, z) -> Block?`: the type at a place, through this tick's drafts [B6].
pub const BLOCK_AT: &str = "patina.world.block_at";
/// `(value) -> (key, len)`: a block value's type's key [base-lib-4, E16].
pub const BLOCK_KEY: &str = "patina.world.block_key";
/// `(x, y, z) -> bool`: whether a place holds nothing (air) [B6].
pub const IS_EMPTY: &str = "patina.world.is_empty";
/// `(x, y, z, key, len) -> (found, value)`: the cell's value when it holds a
/// block of the type `key` [B6; blocks-1].
pub const BLOCK_AS: &str = "patina.world.block_as";
/// `(key, len, area…) -> i64`: how many of an area's cells hold a block of the
/// type `key`, through this tick's drafts [TIER-2 A1].
pub const AREA_COUNT: &str = "patina.world.count";
/// `(key, len, area…, at_most) -> (rows, n)`: those cells, at most `at_most`, as
/// a list of places in the run's memory [TIER-2 A1].
pub const AREA_FIND: &str = "patina.world.find";

/// How an area's read refuses a cell, after "the area was not read".
const AREA_WORDS: [(&str, &str); 2] = [
    ("unloaded", "part of it is not loaded"),
    ("unknown-space", "its world is not open"),
];

/// The function that reads property `name` of a block read as type `key`:
/// `(value) -> value`, a whole number an `i64`, a bool an `i32` [B6; blocks-1].
pub fn prop_of_fn(key: &str, name: &str, boolean: bool) -> String {
    format!("patina.block.of.get.{}.{key}.{name}", kind_word(boolean))
}
/// `(x, y, z, key, len) -> (status, reason, len)`: a block of a type put at a
/// place; status -1, or `EditError`'s case [B6].
pub const SET_BLOCK: &str = "patina.world.set_block";
/// `(x, y, z, by: Player?) -> bool`: whether an edit of a place would pass now,
/// as `by` or as the run's edits act [B6].
pub const CAN_EDIT: &str = "patina.world.can_edit";
/// `(x, y, z, drops) -> (status, reason, len)`: the block at a place broken;
/// status -1, or `EditError`'s case [B6].
pub const BREAK_BLOCK: &str = "patina.world.break_block";
/// `(the stack's four, x, y, z)`: the stack on the ground at the place [B7].
pub const WORLD_DROP: &str = "patina.world.drop";
/// `() -> bool`: whether the sun is down in the run's world [A8].
pub const IS_NIGHT: &str = "patina.clock.is_night";
/// `() -> i64`: the world's time of day, in whole seconds from midnight [A8].
pub const CLOCK_NOW: &str = "patina.clock.now";

impl Glue<'_> {
    /// The run's world: its cell's, or this world (`{0, 0}`) outside a block's run.
    pub(crate) fn run_space(&self, m: &mut Module, b: &mut FnBuilder) -> (Local, Local) {
        let g = self.cell_global(m);
        let c = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        let (hi, lo) = (
            b.set(ValTy::I64, Expr::Op(i64c(0))),
            b.set(ValTy::I64, Expr::Op(i64c(0))),
        );
        b.if_(l(c), |b| {
            let h = b.load(MemTy::I64, l(c), CELL_SPACE_HIGH);
            let w = b.load(MemTy::I64, l(c), CELL_SPACE_LOW);
            b.assign(hi, Expr::Op(l(h)));
            b.assign(lo, Expr::Op(l(w)));
        });
        // Not a block's run: the world the code's entity is in, as the engine says
        // (`world-spaces.space-of`, asked in [`HERE_SPACE`]); the save's own world when
        // it names none, or on an engine that can't say [O8; reach].
        if self.knows_space_of() {
            let none = b.un(UnOp::Eqz, ValTy::I32, l(c));
            b.if_(l(none), |b| {
                let r = b.call_fn(HERE_SPACE, vec![], &[ValTy::I64, ValTy::I64]);
                b.assign(hi, Expr::Op(l(r[0])));
                b.assign(lo, Expr::Op(l(r[1])));
            });
        }
        (hi, lo)
    }

    /// Whether the engine says which world an entity is in (`Entity.world_space`).
    fn knows_space_of(&self) -> bool {
        self.bundle
            .description
            .member("Entity", "world_space")
            .is_ok()
    }

    /// [`HERE_SPACE`]: `space-of` of the entity [`HERE_SET`] kept, `(0, 0)` (the
    /// default world) when there is none, the engine names no world, or this run
    /// may not ask: only the server answers, so a predicted run outside `server { }`
    /// reads the default world on both machines, and the two agree [O8; reach].
    pub(crate) fn here_space_fn(&self, m: &mut Module) -> Result<Function, String> {
        let (space_of, sig, opo) = self
            .space_of(m)
            .ok_or("the engine says no entity's world (`Entity.world_space`)")?;
        let (lo_g, hi_g) = self.here_global(m);
        let mut b = FnBuilder::new(HERE_SPACE, vec![], vec![ValTy::I64, ValTy::I64]);
        let low = b.un(UnOp::ExtendU, ValTy::I32, Operand::Global(lo_g));
        let high = b.un(UnOp::ExtendU, ValTy::I32, Operand::Global(hi_g));
        let up = b.bin64(BinOp::Shl, l(high), i64c(32));
        let h = b.bin64(BinOp::Or, l(up), l(low));
        let none = b.bin64(BinOp::Eq, l(h), i64c(0));
        b.if_(l(none), |b| b.ret(vec![i64c(0), i64c(0)]));
        let server = b.call_fn(crate::predicted::SERVER_SIDE, vec![], &[ValTy::I32])[0];
        let client = b.un(UnOp::Eqz, ValTy::I32, l(server));
        b.if_(l(client), |b| b.ret(vec![i64c(0), i64c(0)]));
        let rp = Self::alloc(&mut b, 24, 8);
        let args = vec![l(h), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: space_of,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, l(rp), 0);
        let named = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(named), |b| b.ret(vec![i64c(0), i64c(0)]));
        let h = b.load(MemTy::I64, l(rp), opo);
        let w = b.load(MemTy::I64, l(rp), opo + 8);
        b.ret(vec![l(h), l(w)]);
        Ok(b.finish())
    }

    /// [`HERE_SPACE`] in a mod whose code keeps no entity: always the default world.
    pub(crate) fn here_space_default_fn(&self) -> Function {
        let mut b = FnBuilder::new(HERE_SPACE, vec![], vec![ValTy::I64, ValTy::I64]);
        b.ret(vec![i64c(0), i64c(0)]);
        b.finish()
    }

    /// `world-spaces.space-of`, its signature and where its answer's id is, on an
    /// engine that publishes it (`Entity.world_space`) [O8; reach].
    fn space_of(
        &self,
        m: &mut Module,
    ) -> Option<(patina_ir::Callee, patina_wasm::abi::CoreSig, u32)> {
        self.bundle
            .description
            .member("Entity", "world_space")
            .ok()?;
        let iface = format!("manifold:world/world-spaces@{}", self.resolved.version);
        let (callee, sig) = self.import(m, &iface, "space-of").ok()?;
        let ret = self.types.result_of(&iface, "space-of").ok()?;
        let (po, _) = self.types.option_payload(&ret).ok()?;
        Some((callee, sig, po))
    }

    /// `world-edit.block-at` of the place `(x, y, z)` (whole numbers, as a place's
    /// parts are) in the run's world. Gives whether the cell was read (not
    /// unloaded, in an open world) and its value; any other refusal fails the
    /// run.
    fn read_cell(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        place: [Local; 3],
    ) -> Result<(Local, Local), String> {
        let (hi, lo) = self.run_space(m, b);
        let edit = self.edit_if();
        let (block_at, sig) = self.import(m, &edit, "block-at")?;
        let ret = self.types.result_of(&edit, "block-at")?;
        let (po, _, err) = self.types.result_payload(&ret)?;
        let err = err.ok_or("`world-edit.block-at` gives no error")?;
        let quiet = [
            self.types.case(&err, "unloaded")?,
            self.types.case(&err, "unknown-space")?,
        ];
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let mut args = vec![l(hi), l(lo)];
        for v in place {
            args.push(l(b.un(UnOp::Wrap, ValTy::I64, l(v))));
        }
        args.push(l(rp));
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: block_at,
            args,
            results: vec![],
        });
        let read = b.set(ValTy::I32, Expr::Op(i32c(1)));
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| {
            let case = b.load(MemTy::U8, l(rp), po);
            for q in quiet {
                let is = b.bin32(BinOp::Eq, l(case), i32c(q as i32));
                b.if_(l(is), |b| b.assign(read, Expr::Op(i32c(0))));
            }
        });
        // What isn't loaded, or is in no open world, is read as nothing; any other
        // refusal is the run's failure.
        let refused = b.bin32(BinOp::And, l(failed), l(read));
        let mut said = Ok(());
        b.if_(l(refused), |b| {
            let words = self.edit_words(m);
            said = self.refuse_saying(b, m, &ret, rp, "the block was not read", &[], words);
        });
        said?;
        let value = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.if_(l(read), |b| {
            let v = b.load(MemTy::I32, l(rp), po);
            b.assign(value, Expr::Op(l(v)));
        });
        Ok((read, value))
    }

    /// [`POSITION`]: the run's cell's place.
    /// The run's block's cell, its three coordinates as `s32`s, read in `b`
    /// [screens-text-1].
    pub(crate) fn run_cell(&self, m: &mut Module, b: &mut FnBuilder) -> [Local; 3] {
        let g = self.cell_global(m);
        let c = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        [CELL_X, CELL_Y, CELL_Z].map(|at| b.load(MemTy::I32, l(c), at))
    }

    pub fn position_of_block_fn(&self, m: &mut Module) -> Result<Function, String> {
        let g = self.cell_global(m);
        let mut b = FnBuilder::new(POSITION, vec![], vec![ValTy::I64; 3]);
        let c = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        let mut out = Vec::new();
        for at in [CELL_X, CELL_Y, CELL_Z] {
            let v = b.load(MemTy::I32, l(c), at);
            out.push(l(b.un(UnOp::ExtendS, ValTy::I32, l(v))));
        }
        b.ret(out);
        Ok(b.finish())
    }

    /// [`BLOCK_AT`]: the cell's value, its type (`block-values.type-of`) and the
    /// type's key (`entity.asset-key` under `manifold:block`); none where nothing
    /// was read.
    pub fn block_at_fn(&self, m: &mut Module) -> Result<Function, String> {
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (asset_key, key_sig) = self.import(m, &entity_if, "asset-key")?;
        let key_ret = self.types.result_of(&entity_if, "asset-key")?;
        let (kpo, kok, _) = self.types.result_payload(&key_ret)?;
        let (some_po, _) = self
            .types
            .option_payload(&kok.ok_or("asset-key gives nothing")?)?;
        let (reg, reg_len) = Self::text(m, BLOCK_REGISTRY);
        let (lacks, lacks_len) = Self::text(m, "the game has no key for the block there");
        let mut b = FnBuilder::new(
            BLOCK_AT,
            vec![ValTy::I64; 3],
            vec![ValTy::I32, ValTy::I32, ValTy::I32],
        );
        let place = [b.param(0), b.param(1), b.param(2)];
        let (read, value) = self.read_cell(m, &mut b, place)?;
        let none = b.un(UnOp::Eqz, ValTy::I32, l(read));
        b.if_(l(none), |b| b.ret(vec![i32c(0), i32c(0), i32c(0)]));
        let (tp, tpo) = self.value_call(m, &mut b, "type-of", vec![l(value)], "type")?;
        let ty = b.load(MemTy::I32, l(tp), tpo);
        let kp = Self::alloc(&mut b, self.types.size(&key_ret).max(16), 8);
        let args = vec![reg, reg_len, l(ty), l(kp)];
        self.checked_read(&key_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: asset_key,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &key_ret, kp, "the block's type was not named")?;
        let some = b.load(MemTy::U8, l(kp), kpo);
        let missing = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(missing), |b| {
            b.call_fn(FAIL_HERE, vec![lacks.clone(), lacks_len.clone()], &[]);
        });
        let p = b.load(MemTy::I32, l(kp), kpo + some_po);
        let n = b.load(MemTy::I32, l(kp), kpo + some_po + 4);
        b.ret(vec![i32c(1), l(p), l(n)]);
        Ok(b.finish())
    }

    /// [`BLOCK_KEY`]: a block value's type (`block-values.type-of`) and its key
    /// (`entity.asset-key` under `manifold:block`): what a body's placed or broken
    /// block is named by [base-lib-4, E16].
    pub fn block_key_fn(&self, m: &mut Module) -> Result<Function, String> {
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (asset_key, key_sig) = self.import(m, &entity_if, "asset-key")?;
        let key_ret = self.types.result_of(&entity_if, "asset-key")?;
        let (kpo, kok, _) = self.types.result_payload(&key_ret)?;
        let (some_po, _) = self
            .types
            .option_payload(&kok.ok_or("asset-key gives nothing")?)?;
        let (reg, reg_len) = Self::text(m, BLOCK_REGISTRY);
        let (lacks, lacks_len) = Self::text(m, "the game has no key for the block");
        let mut b = FnBuilder::new(BLOCK_KEY, vec![ValTy::I32], vec![ValTy::I32, ValTy::I32]);
        let value = b.param(0);
        let (tp, tpo) = self.value_call(m, &mut b, "type-of", vec![l(value)], "type")?;
        let ty = b.load(MemTy::I32, l(tp), tpo);
        let kp = Self::alloc(&mut b, self.types.size(&key_ret).max(16), 8);
        let args = vec![reg, reg_len, l(ty), l(kp)];
        self.checked_read(&key_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: asset_key,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &key_ret, kp, "the block's type was not named")?;
        let some = b.load(MemTy::U8, l(kp), kpo);
        let missing = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(missing), |b| {
            b.call_fn(FAIL_HERE, vec![lacks.clone(), lacks_len.clone()], &[]);
        });
        let p = b.load(MemTy::I32, l(kp), kpo + some_po);
        let n = b.load(MemTy::I32, l(kp), kpo + some_po + 4);
        b.ret(vec![l(p), l(n)]);
        Ok(b.finish())
    }

    /// [`BLOCK_AS`]: the cell's value when it holds a block of the type `key`
    /// names (`block-values.type-of`, against `entity.asset-id` under
    /// `manifold:block`); none where nothing was read, it holds another type, or
    /// the game lacks the type [B6; blocks-1].
    pub fn block_as_fn(&self, m: &mut Module) -> Result<Function, String> {
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (asset_id, id_sig) = self.import(m, &entity_if, "asset-id")?;
        let id_ret = self.types.result_of(&entity_if, "asset-id")?;
        let (id_po, id_ok, _) = self.types.result_payload(&id_ret)?;
        let (some_po, _) = self
            .types
            .option_payload(&id_ok.ok_or("`entity.asset-id` gives nothing")?)?;
        let (reg, reg_len) = Self::text(m, BLOCK_REGISTRY);
        let mut b = FnBuilder::new(
            BLOCK_AS,
            vec![ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let place = [b.param(0), b.param(1), b.param(2)];
        let (key, key_len) = (b.param(3), b.param(4));
        let (read, value) = self.read_cell(m, &mut b, place)?;
        let none = b.un(UnOp::Eqz, ValTy::I32, l(read));
        b.if_(l(none), |b| b.ret(vec![i32c(0), i32c(0)]));
        let (tp, tpo) = self.value_call(m, &mut b, "type-of", vec![l(value)], "type")?;
        let ty = b.load(MemTy::I32, l(tp), tpo);
        let ip = Self::alloc(&mut b, self.types.size(&id_ret).max(16), 8);
        let args = vec![reg, reg_len, l(key), l(key_len), l(ip)];
        self.checked_read(&id_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: asset_id,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(
            &mut b,
            m,
            &id_ret,
            ip,
            "the type a block is read as was not looked up",
        )?;
        let some = b.load(MemTy::U8, l(ip), id_po);
        let lacks = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(lacks), |b| b.ret(vec![i32c(0), i32c(0)]));
        let id = b.load(MemTy::I32, l(ip), id_po + some_po);
        let same = b.bin32(BinOp::Eq, l(ty), l(id));
        b.ret(vec![l(same), l(value)]);
        Ok(b.finish())
    }

    /// [`AREA_COUNT`] and, with `find`, [`AREA_FIND`]: an area's cells, from its
    /// smaller corner along `x`, then `z`, then up `y` (as `area.cells` lists them),
    /// each read with `world-edit.block-at` through this tick's drafts, its type
    /// (`block-values.type-of`) asked only when the value differs from the cell
    /// before. An area of more than [`patina_ir::lower::AREA_CELLS`] cells, a cell
    /// not read (not loaded, no open world) and a type the game lacks fail the run:
    /// an area is read whole or not at all [TIER-2 A1].
    pub fn area_scan_fn(&self, m: &mut Module, find: bool) -> Result<Function, String> {
        let area = self.area.clone();
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (asset_id, id_sig) = self.import(m, &entity_if, "asset-id")?;
        let id_ret = self.types.result_of(&entity_if, "asset-id")?;
        let (id_po, id_ok, _) = self.types.result_payload(&id_ret)?;
        let (some_po, _) = self
            .types
            .option_payload(&id_ok.ok_or("`entity.asset-id` gives nothing")?)?;
        let edit = self.edit_if();
        let (block_at, at_sig) = self.import(m, &edit, "block-at")?;
        let at_ret = self.types.result_of(&edit, "block-at")?;
        let (at_po, _, _) = self.types.result_payload(&at_ret)?;
        let values = self.values_if();
        let (type_of, ty_sig) = self.import(m, &values, "type-of")?;
        let ty_ret = self.types.result_of(&values, "type-of")?;
        let (ty_po, _, _) = self.types.result_payload(&ty_ret)?;
        let name = if find { "find" } else { "count" };
        let (reg, reg_len) = Self::text(m, BLOCK_REGISTRY);
        let (lacks, lacks_len) = Self::text(
            m,
            &format!("the game has no block of the type `{name}` names"),
        );
        let (big, big_len) = Self::text(
            m,
            &format!(
                "an area is read {} cells at most, and this one holds more",
                patina_ir::lower::AREA_CELLS
            ),
        );
        let mut params = vec![ValTy::I32, ValTy::I32];
        params.extend(area.iter().copied());
        if find {
            params.push(ValTy::I64);
        }
        let results = if find {
            vec![ValTy::I32, ValTy::I32]
        } else {
            vec![ValTy::I64]
        };
        let mut b = FnBuilder::new(if find { AREA_FIND } else { AREA_COUNT }, params, results);
        let (key, key_len) = (b.param(0), b.param(1));
        let shape: Vec<Local> = (0..area.len()).map(|k| b.param(2 + k)).collect();
        // The area's bounds and each axis' width; a span past the cap is refused
        // before the product, which then can't wrap. A sphere or a column is read
        // over its bounds, each cell it holds.
        let bounds = crate::shapes::ends(&mut b, &shape)?;
        let mut lo = Vec::new();
        let mut width = Vec::new();
        let too_big = b.set(ValTy::I32, Expr::Op(i32c(0)));
        for (a, z) in bounds {
            let span = b.bin64(BinOp::Sub, l(z), l(a));
            let over = b.bin64(BinOp::GeU, l(span), i64c(patina_ir::lower::AREA_CELLS));
            b.assign(
                too_big,
                Expr::Bin(BinOp::Or, ValTy::I32, l(too_big), l(over)),
            );
            lo.push(a);
            width.push(b.bin64(BinOp::Add, l(span), i64c(1)));
        }
        let xz = b.bin64(BinOp::Mul, l(width[0]), l(width[2]));
        let n = b.bin64(BinOp::Mul, l(xz), l(width[1]));
        let over = b.bin64(BinOp::LtU, i64c(patina_ir::lower::AREA_CELLS), l(n));
        b.assign(
            too_big,
            Expr::Bin(BinOp::Or, ValTy::I32, l(too_big), l(over)),
        );
        b.if_(l(too_big), |b| {
            b.call_fn(FAIL_HERE, vec![big.clone(), big_len.clone()], &[]);
        });
        // The kind's type, once.
        let ip = Self::alloc(&mut b, self.types.size(&id_ret).max(16), 8);
        let args = vec![reg, reg_len, l(key), l(key_len), l(ip)];
        self.checked_read(&id_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: asset_id,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(
            &mut b,
            m,
            &id_ret,
            ip,
            &format!("the type `{name}` names was not looked up"),
        )?;
        let some = b.load(MemTy::U8, l(ip), id_po);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(none), |b| {
            b.call_fn(FAIL_HERE, vec![lacks.clone(), lacks_len.clone()], &[]);
        });
        let want = b.load(MemTy::I32, l(ip), id_po + some_po);
        // A find's list, room for as many as it may give.
        let (rows, cap) = (b.local(ValTy::I32), b.local(ValTy::I64));
        if find {
            let at_most = b.param(2 + area.len());
            let neg = b.bin64(BinOp::LtS, l(at_most), i64c(0));
            b.assign(cap, Expr::Op(l(at_most)));
            b.if_(l(neg), |b| b.assign(cap, Expr::Op(i64c(0))));
            let less = b.bin64(BinOp::LtS, l(n), l(cap));
            b.if_(l(less), |b| b.assign(cap, Expr::Op(l(n))));
            let cap32 = b.un(UnOp::Wrap, ValTy::I64, l(cap));
            let bytes = b.bin32(BinOp::Mul, l(cap32), i32c(24));
            let at = b.call_fn(
                patina_ir::runtime::ALLOC,
                vec![l(bytes), i32c(8)],
                &[ValTy::I32],
            )[0];
            b.assign(rows, Expr::Op(l(at)));
        }
        let (hi, lo_space) = self.run_space(m, &mut b);
        let rp = Self::alloc(&mut b, self.types.size(&at_ret).max(16), 8);
        let tp = Self::alloc(&mut b, self.types.size(&ty_ret).max(16), 8);
        let (i, found) = (
            b.set(ValTy::I64, Expr::Op(i64c(0))),
            b.set(ValTy::I64, Expr::Op(i64c(0))),
        );
        // The value read last and whether its type matched; none read yet.
        let (seen, last, hit) = (
            b.set(ValTy::I32, Expr::Op(i32c(0))),
            b.set(ValTy::I32, Expr::Op(i32c(0))),
            b.set(ValTy::I32, Expr::Op(i32c(0))),
        );
        let mut said: Result<(), String> = Ok(());
        b.loop_(|b| {
            let done = b.bin64(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            if find {
                let full = b.bin64(BinOp::GeS, l(found), l(cap));
                b.emit(Inst::BrIf(l(full), 1));
            }
            let along = |b: &mut FnBuilder, v: Local, w: Local, lo: Local| {
                let off = b.bin64(BinOp::RemU, l(v), l(w));
                b.bin64(BinOp::Add, l(lo), l(off))
            };
            let x = along(b, i, width[0], lo[0]);
            let rest = b.bin64(BinOp::DivU, l(i), l(width[0]));
            let z = along(b, rest, width[2], lo[2]);
            let up = b.bin64(BinOp::DivU, l(i), l(xz));
            let y = b.bin64(BinOp::Add, l(lo[1]), l(up));
            // Only the cells the shape holds are read.
            let held = crate::shapes::holds(b, &shape, [x, y, z]);
            b.if_(l(held), |b| {
                let mut args = vec![l(hi), l(lo_space)];
                for v in [x, y, z] {
                    args.push(l(b.un(UnOp::Wrap, ValTy::I64, l(v))));
                }
                args.push(l(rp));
                if let Err(e) = self.checked_read(&at_sig, &args, b) {
                    said = Err(e);
                    return;
                }
                b.emit(Inst::Call {
                    callee: block_at.clone(),
                    args,
                    results: vec![],
                });
                if let Err(e) =
                    self.refuse_saying(b, m, &at_ret, rp, "the area was not read", &[], &AREA_WORDS)
                {
                    said = Err(e);
                    return;
                }
                let value = b.load(MemTy::I32, l(rp), at_po);
                let same = b.bin32(BinOp::Eq, l(value), l(last));
                let known = b.bin32(BinOp::And, l(same), l(seen));
                let fresh = b.un(UnOp::Eqz, ValTy::I32, l(known));
                let mut inner: Result<(), String> = Ok(());
                b.if_(l(fresh), |b| {
                    let args = vec![l(value), l(tp)];
                    if let Err(e) = self.checked_read(&ty_sig, &args, b) {
                        inner = Err(e);
                        return;
                    }
                    b.emit(Inst::Call {
                        callee: type_of.clone(),
                        args,
                        results: vec![],
                    });
                    if let Err(e) = self.refuse_saying(
                        b,
                        m,
                        &ty_ret,
                        tp,
                        "the area was not read",
                        &[],
                        &[("unknown-value", "a cell holds no block the game knows")],
                    ) {
                        inner = Err(e);
                        return;
                    }
                    let ty = b.load(MemTy::I32, l(tp), ty_po);
                    b.assign(hit, Expr::Bin(BinOp::Eq, ValTy::I32, l(ty), l(want)));
                    b.assign(last, Expr::Op(l(value)));
                    b.assign(seen, Expr::Op(i32c(1)));
                });
                if let Err(e) = inner {
                    said = Err(e);
                    return;
                }
                b.if_(l(hit), |b| {
                    if find {
                        let k = b.un(UnOp::Wrap, ValTy::I64, l(found));
                        let off = b.bin32(BinOp::Mul, l(k), i32c(24));
                        let row = b.bin32(BinOp::Add, l(rows), l(off));
                        b.store(MemTy::I64, l(row), 0, l(x));
                        b.store(MemTy::I64, l(row), 8, l(y));
                        b.store(MemTy::I64, l(row), 16, l(z));
                    }
                    b.assign(found, Expr::Bin(BinOp::Add, ValTy::I64, l(found), i64c(1)));
                });
            });
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I64, l(i), i64c(1)));
            b.emit(Inst::Br(0));
        });
        said?;
        if find {
            let n32 = b.un(UnOp::Wrap, ValTy::I64, l(found));
            b.ret(vec![l(rows), l(n32)]);
        } else {
            b.ret(vec![l(found)]);
        }
        Ok(b.finish())
    }

    /// A block read as type `key`: its property `name`'s slot for that type and
    /// its lowest value, asked once and kept (`slot`), and its value on a block
    /// value (`get`) [B6; blocks-1]. A property the engine now gives another kind
    /// fails the run in words, as the run's own block's does.
    pub(crate) fn prop_of_fns(
        &self,
        m: &mut Module,
        key: &str,
        name: &str,
        boolean: bool,
    ) -> Result<Vec<Function>, String> {
        let (known, slot_g, low_g) = (m.global(0), m.global(0), m.global(0));
        let iface = self.values_if();
        let ret = self.types.result_of(&iface, "prop-slot")?;
        let (_, ok, _) = self.types.result_payload(&ret)?;
        let info = ok.ok_or("`block-values.prop-slot` gives no slot")?;
        let (slot_off, _) = self.types.field(&info, "slot")?;
        let (kind_off, kind) = self.types.field(&info, "kind")?;
        let kind_po = self.types.variant_payload(&kind)?;
        let want = self
            .types
            .case(&kind, if boolean { "boolean" } else { "int" })?;
        let what = if boolean {
            "true or false"
        } else {
            "a whole number"
        };
        let (changed, changed_len) = Self::text(
            m,
            &format!("the game's block definitions no longer make `{key}`'s `{name}` {what}"),
        );
        let (nm, nm_len) = Self::text(m, name);
        let slot_name = format!("patina.block.of.slot.{}.{key}.{name}", kind_word(boolean));
        let mut b = FnBuilder::new(&slot_name, vec![], vec![ValTy::I32, ValTy::I32]);
        let k = b.set(ValTy::I32, Expr::Op(Operand::Global(known)));
        b.if_(l(k), |b| {
            let s = b.set(ValTy::I32, Expr::Op(Operand::Global(slot_g)));
            let low = b.set(ValTy::I32, Expr::Op(Operand::Global(low_g)));
            b.ret(vec![l(s), l(low)]);
        });
        let ty = self.block_type_id(m, &mut b, key)?;
        let (rp, po) = self.value_call(m, &mut b, "prop-slot", vec![l(ty), nm, nm_len], name)?;
        let found = b.load(MemTy::U8, l(rp), po + kind_off);
        let other = b.bin32(BinOp::Ne, l(found), i32c(want as i32));
        b.if_(l(other), |b| {
            b.call_fn(FAIL_HERE, vec![changed.clone(), changed_len.clone()], &[]);
        });
        let slot = b.load(MemTy::I32, l(rp), po + slot_off);
        let low = if boolean {
            i32c(0)
        } else {
            l(b.load(MemTy::I32, l(rp), po + kind_off + kind_po))
        };
        b.emit(Inst::SetGlobal(known, i32c(1)));
        b.emit(Inst::SetGlobal(slot_g, l(slot)));
        b.emit(Inst::SetGlobal(low_g, low.clone()));
        b.ret(vec![l(slot), low]);
        let slot_fn = b.finish();

        let out = if boolean { ValTy::I32 } else { ValTy::I64 };
        let mut b = FnBuilder::new(prop_of_fn(key, name, boolean), vec![ValTy::I32], vec![out]);
        let value = b.param(0);
        let found = b.call_fn(&slot_name, vec![], &[ValTy::I32, ValTy::I32]);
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
        Ok(vec![slot_fn, b.finish()])
    }

    /// [`IS_EMPTY`]: whether the cell holds air (value 0). What isn't loaded isn't
    /// empty.
    pub fn is_empty_fn(&self, m: &mut Module) -> Result<Function, String> {
        let mut b = FnBuilder::new(IS_EMPTY, vec![ValTy::I64; 3], vec![ValTy::I32]);
        let place = [b.param(0), b.param(1), b.param(2)];
        let (read, value) = self.read_cell(m, &mut b, place)?;
        let air = b.un(UnOp::Eqz, ValTy::I32, l(value));
        let empty = b.bin32(BinOp::And, l(read), l(air));
        b.ret(vec![l(empty)]);
        Ok(b.finish())
    }

    /// [`SET_BLOCK`]: the type's default value (`entity.asset-id`, then
    /// `block-values.default-value`) set at the place, checked at the call and
    /// drafted: as the player who caused the run (a use; the mod then needs
    /// `build.act-as-player`), else as the mod [B6]. `unloaded`, `protected(reason)` and `busy` are the
    /// script's `EditError`; any other refusal fails the run.
    pub fn set_block_fn(&self, m: &mut Module) -> Result<Function, String> {
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (asset_id, id_sig) = self.import(m, &entity_if, "asset-id")?;
        let id_ret = self.types.result_of(&entity_if, "asset-id")?;
        let (id_po, id_ok, _) = self.types.result_payload(&id_ret)?;
        let (some_po, _) = self
            .types
            .option_payload(&id_ok.ok_or("`entity.asset-id` gives nothing")?)?;
        let edit = self.edit_if();
        let (set_block, sig) = self.import(m, &edit, "set-block")?;
        let ret = self.types.result_of(&edit, "set-block")?;
        let (po, _, err) = self.types.result_payload(&ret)?;
        let err = err.ok_or("`world-edit.set-block` gives no error")?;
        let words_at = po + self.types.variant_payload(&err)?;
        // The engine's cases the script names, as the script's `EditError` numbers
        // them: unloaded 0, protected 1, busy 2.
        let own: Vec<(u32, i32)> = [("unloaded", 0), ("protected", 1), ("busy", 2)]
            .iter()
            .map(|(name, k)| Ok((self.types.case(&err, name)?, *k)))
            .collect::<Result<_, String>>()?;
        let actor = self.types.param_of(&edit, "set-block", "actor")?;
        let mod_self = self.types.case(&actor, "mod-self")?;
        let player_case = self.types.case(&actor, "player")?;
        let actor_flat = self.types.flat(&actor)?;
        let (reg, reg_len) = Self::text(m, BLOCK_REGISTRY);
        let (lacks, lacks_len) =
            Self::text(m, "the game has no block of the type `set_block` names");
        let mut b = FnBuilder::new(
            SET_BLOCK,
            vec![ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32, ValTy::I32],
        );
        let place = [b.param(0), b.param(1), b.param(2)];
        let (key, key_len) = (b.param(3), b.param(4));
        let ip = Self::alloc(&mut b, self.types.size(&id_ret).max(16), 8);
        let args = vec![reg, reg_len, l(key), l(key_len), l(ip)];
        self.checked_read(&id_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: asset_id,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(
            &mut b,
            m,
            &id_ret,
            ip,
            "the type `set_block` names was not looked up",
        )?;
        let some = b.load(MemTy::U8, l(ip), id_po);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(none), |b| {
            b.call_fn(FAIL_HERE, vec![lacks.clone(), lacks_len.clone()], &[]);
        });
        let ty = b.load(MemTy::I32, l(ip), id_po + some_po);
        let (vp, vpo) = self.value_call(m, &mut b, "default-value", vec![l(ty)], "type")?;
        let value = b.load(MemTy::I32, l(vp), vpo);
        let (hi, lo) = self.run_space(m, &mut b);
        // `actor`: the player who caused the run, else the mod.
        let [who, peer, ph, pl] = self.run_actor(m, &mut b, mod_self, player_case);
        let mut args = fill(vec![l(who), l(peer), l(ph), l(pl)], &actor_flat);
        args.extend([l(hi), l(lo)]);
        for v in place {
            args.push(l(b.un(UnOp::Wrap, ValTy::I64, l(v))));
        }
        args.push(l(value));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        args.push(l(rp));
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: set_block,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| {
            let case = b.load(MemTy::U8, l(rp), po);
            for (engine, k) in &own {
                let is = b.bin32(BinOp::Eq, l(case), i32c(*engine as i32));
                b.if_(l(is), |b| {
                    // `protected` carries the engine's words; the others nothing.
                    let (p, n) = if *k == 1 {
                        (
                            l(b.load(MemTy::I32, l(rp), words_at)),
                            l(b.load(MemTy::I32, l(rp), words_at + 4)),
                        )
                    } else {
                        (i32c(0), i32c(0))
                    };
                    b.ret(vec![i32c(*k), p, n]);
                });
            }
        });
        let words = self.edit_words(m);
        self.refuse_saying(&mut b, m, &ret, rp, "the block was not set", &[], words)?;
        b.ret(vec![i32c(-1), i32c(0), i32c(0)]);
        Ok(b.finish())
    }

    /// Who the run's edits act as (`world-edit.actor`'s case and a player's
    /// connection and durable id): the player who caused the run (a use, a request,
    /// a block's event that names them, or the run that started a call), else the
    /// mod [B6]. A player who has left since a call that keeps them paused is asked
    /// for by no connection, which the engine refuses.
    pub(crate) fn run_actor(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        mod_self: u32,
        player_case: u32,
    ) -> [Local; 4] {
        let g = self.actor_global(m);
        let who = b.set(ValTy::I32, Expr::Op(i32c(mod_self as i32)));
        let peer = b.set(ValTy::I64, Expr::Op(i64c(0)));
        let (ph, pl) = (
            b.set(ValTy::I64, Expr::Op(i64c(0))),
            b.set(ValTy::I64, Expr::Op(i64c(0))),
        );
        let rec = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        b.if_(l(rec), |b| {
            b.assign(who, Expr::Op(i32c(player_case as i32)));
            for (to, at) in [(peer, ACTOR_PEER), (ph, ACTOR_HIGH), (pl, ACTOR_LOW)] {
                let v = b.load(MemTy::I64, l(rec), at);
                b.assign(to, Expr::Op(l(v)));
            }
        });
        [who, peer, ph, pl]
    }

    /// [`CAN_EDIT`]: `world-edit.may-edit` of the place in the run's world, as
    /// `by` (a `Player?`: its tag, then its five values) when it is given, else as
    /// the run's own edits act. Whether the edit would pass: any refusal is no
    /// [B6].
    pub fn can_edit_fn(&self, m: &mut Module) -> Result<Function, String> {
        let edit = self.edit_if();
        let (may_edit, sig) = self.import(m, &edit, "may-edit")?;
        let ret = self.types.result_of(&edit, "may-edit")?;
        let actor = self.types.param_of(&edit, "may-edit", "actor")?;
        let mod_self = self.types.case(&actor, "mod-self")?;
        let player_case = self.types.case(&actor, "player")?;
        let actor_flat = self.types.flat(&actor)?;
        let mut params = vec![ValTy::I64; 3];
        params.push(ValTy::I32);
        params.extend([ValTy::I64; 5]);
        let mut b = FnBuilder::new(CAN_EDIT, params, vec![ValTy::I32]);
        let place = [b.param(0), b.param(1), b.param(2)];
        let (given, peer, hi, lo) = (b.param(3), b.param(4), b.param(5), b.param(6));
        let (space_hi, space_lo) = self.run_space(m, &mut b);
        let [who, p, ph, pl] = self.run_actor(m, &mut b, mod_self, player_case);
        b.if_(l(given), |b| {
            b.assign(who, Expr::Op(i32c(player_case as i32)));
            b.assign(p, Expr::Op(l(peer)));
            b.assign(ph, Expr::Op(l(hi)));
            b.assign(pl, Expr::Op(l(lo)));
        });
        let mut args = fill(vec![l(who), l(p), l(ph), l(pl)], &actor_flat);
        args.extend([l(space_hi), l(space_lo)]);
        for v in place {
            args.push(l(b.un(UnOp::Wrap, ValTy::I64, l(v))));
        }
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        args.push(l(rp));
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: may_edit,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, l(rp), 0);
        let may = b.un(UnOp::Eqz, ValTy::I32, l(failed));
        b.ret(vec![l(may)]);
        Ok(b.finish())
    }

    /// [`BREAK_BLOCK`]: `world-edit.break-block` at the place in the run's world,
    /// its items dropping when `drops` is set, as the run's edits act; checked at
    /// the call and drafted [B6]. `unloaded`, `protected(reason)` and `busy` are
    /// the script's `EditError`; any other refusal fails the run.
    pub fn break_block_fn(&self, m: &mut Module) -> Result<Function, String> {
        let edit = self.edit_if();
        let (break_block, sig) = self.import(m, &edit, "break-block")?;
        let ret = self.types.result_of(&edit, "break-block")?;
        let (po, _, err) = self.types.result_payload(&ret)?;
        let err = err.ok_or("`world-edit.break-block` gives no error")?;
        let words_at = po + self.types.variant_payload(&err)?;
        let own: Vec<(u32, i32)> = [("unloaded", 0), ("protected", 1), ("busy", 2)]
            .iter()
            .map(|(name, k)| Ok((self.types.case(&err, name)?, *k)))
            .collect::<Result<_, String>>()?;
        let actor = self.types.param_of(&edit, "break-block", "actor")?;
        let mod_self = self.types.case(&actor, "mod-self")?;
        let player_case = self.types.case(&actor, "player")?;
        let actor_flat = self.types.flat(&actor)?;
        let mut b = FnBuilder::new(
            BREAK_BLOCK,
            vec![ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I32],
            vec![ValTy::I32, ValTy::I32, ValTy::I32],
        );
        let place = [b.param(0), b.param(1), b.param(2)];
        let drops = b.param(3);
        let (hi, lo) = self.run_space(m, &mut b);
        let [who, peer, ph, pl] = self.run_actor(m, &mut b, mod_self, player_case);
        let mut args = fill(vec![l(who), l(peer), l(ph), l(pl)], &actor_flat);
        args.extend([l(hi), l(lo)]);
        for v in place {
            args.push(l(b.un(UnOp::Wrap, ValTy::I64, l(v))));
        }
        args.push(l(drops));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        args.push(l(rp));
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: break_block,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| {
            let case = b.load(MemTy::U8, l(rp), po);
            for (engine, k) in &own {
                let is = b.bin32(BinOp::Eq, l(case), i32c(*engine as i32));
                b.if_(l(is), |b| {
                    let (p, n) = if *k == 1 {
                        (
                            l(b.load(MemTy::I32, l(rp), words_at)),
                            l(b.load(MemTy::I32, l(rp), words_at + 4)),
                        )
                    } else {
                        (i32c(0), i32c(0))
                    };
                    b.ret(vec![i32c(*k), p, n]);
                });
            }
        });
        let words = self.edit_words(m);
        self.refuse_saying(&mut b, m, &ret, rp, "the block was not broken", &[], words)?;
        b.ret(vec![i32c(-1), i32c(0), i32c(0)]);
        Ok(b.finish())
    }

    /// [`WORLD_DROP`]: the held stack placed on the ground at the centre of the
    /// place, in the run's world (`amounts.place` with `GuestInto::Ground { space,
    /// at, reserved_for: none, policy: none }`) [B7]. A refusal fails the run in
    /// words: the run is undone, so the stack is never lost.
    pub fn world_drop_fn(&self, m: &mut Module) -> Result<Function, String> {
        let mut b = FnBuilder::new(
            WORLD_DROP,
            vec![
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
            ],
            vec![],
        );
        let held = b.param(0);
        let place = [b.param(4), b.param(5), b.param(6)];
        // A mint of none gave no stack: nothing to drop.
        let nothing = b.un(UnOp::Eqz, ValTy::I32, l(held));
        b.if_(l(nothing), |b| b.ret(vec![]));
        let (hi, lo) = self.run_space(m, &mut b);
        let buf = Self::alloc(&mut b, 64, 8);
        b.store(MemTy::U8, l(buf), 0, i32c(2));
        // The world's 16 bytes, high half first, each half big-endian.
        for (half, at) in [(hi, 1u32), (lo, 9)] {
            for k in 0..8u32 {
                let byte = b.bin64(BinOp::ShrU, l(half), i64c(i64::from(56 - 8 * k)));
                let byte = b.un(UnOp::Wrap, ValTy::I64, l(byte));
                b.store(MemTy::U8, l(buf), at + k, l(byte));
            }
        }
        for (k, v) in place.into_iter().enumerate() {
            let f = b.un(UnOp::I64ToF64, ValTy::I64, l(v));
            let c = b.set(
                ValTy::F64,
                Expr::Bin(BinOp::Add, ValTy::F64, l(f), Operand::F64(0.5f64.to_bits())),
            );
            b.store(MemTy::F64, l(buf), 17 + 8 * k as u32, l(c));
        }
        // No player the drop is held for, the default policy.
        b.store(MemTy::U8, l(buf), 41, i32c(0));
        b.store(MemTy::U8, l(buf), 42, i32c(0));
        let words = CallWords {
            not_permitted: Some("the mod may not put items on the ground here"),
            other: Some("the items were not dropped"),
            ..CallWords::default()
        };
        self.amount_call_with(
            m,
            &mut b,
            "place",
            vec![l(held), l(buf), i32c(43)],
            Gives::Nothing,
            false,
            &words,
        )?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`IS_NIGHT`]: `world-time.sun-of` the run's world: its `is-night`; false in a
    /// world with no day.
    pub fn is_night_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:world/world-time@{}", self.resolved.version);
        let (sun_of, sig) = self.import(m, &iface, "sun-of")?;
        let ret = self.types.result_of(&iface, "sun-of")?;
        let (spo, sun) = self.types.option_payload(&ret)?;
        let (night_at, _) = self.types.field(&sun, "is-night")?;
        let mut b = FnBuilder::new(IS_NIGHT, vec![], vec![ValTy::I32]);
        let (hi, lo) = self.run_space(m, &mut b);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(hi), l(lo), l(rp)];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: sun_of,
            args,
            results: vec![],
        });
        let some = b.load(MemTy::U8, l(rp), 0);
        let night = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.if_(l(some), |b| {
            let n = b.load(MemTy::U8, l(rp), spo + night_at);
            b.assign(night, Expr::Op(l(n)));
        });
        b.ret(vec![l(night)]);
        Ok(b.finish())
    }

    /// `world.clock.now`: the sun's day fraction in the run's world as whole
    /// seconds from midnight, 0 to 86,399; noon in a world with no day, where
    /// `is_night` is false (dec:934) [A8].
    pub fn clock_now_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:world/world-time@{}", self.resolved.version);
        let (sun_of, sig) = self.import(m, &iface, "sun-of")?;
        let ret = self.types.result_of(&iface, "sun-of")?;
        let (spo, sun) = self.types.option_payload(&ret)?;
        let (fraction_at, _) = self.types.field(&sun, "day-fraction")?;
        let mut b = FnBuilder::new(CLOCK_NOW, vec![], vec![ValTy::I64]);
        let (hi, lo) = self.run_space(m, &mut b);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(hi), l(lo), l(rp)];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: sun_of,
            args,
            results: vec![],
        });
        let some = b.load(MemTy::U8, l(rp), 0);
        let secs = b.set(ValTy::I64, Expr::Op(i64c(43_200)));
        b.if_(l(some), |b| {
            let bits = b.load(MemTy::I32, l(rp), spo + fraction_at);
            let f = b.set(
                ValTy::F64,
                Expr::Un(UnOp::F32BitsToF64, ValTy::I32, l(bits)),
            );
            let x = b.set(
                ValTy::F64,
                Expr::Bin(
                    BinOp::Mul,
                    ValTy::F64,
                    l(f),
                    Operand::F64(86_400f64.to_bits()),
                ),
            );
            let x = b.set(ValTy::F64, Expr::Un(UnOp::FFloor, ValTy::F64, l(x)));
            let n = b.set(ValTy::I64, Expr::Un(UnOp::F64ToI64, ValTy::F64, l(x)));
            // A fraction a hair under 1, or a stray one past it, is still today.
            let low = b.bin64(BinOp::LtS, l(n), i64c(0));
            b.if_(l(low), |b| b.assign(n, Expr::Op(i64c(0))));
            let high = b.bin64(BinOp::GtS, l(n), i64c(86_399));
            b.if_(l(high), |b| b.assign(n, Expr::Op(i64c(86_399))));
            b.assign(secs, Expr::Op(l(n)));
        });
        b.ret(vec![l(secs)]);
        Ok(b.finish())
    }
}

/// Before a record's parts: the record's own nested run (open since the record
/// began) is committed, and the parts are marked from 0, so a trap in a part is
/// blamed on it alone (`host-events.handled-parts`, D06). After them the caller
/// begins a run again, for the record's `handled`.
pub(crate) fn part_runs_open(
    b: &mut FnBuilder,
    commit: &patina_ir::Callee,
    parts: Option<&patina_ir::Callee>,
) {
    let Some(parts) = parts else { return };
    b.call(commit.clone(), vec![], &[ValTy::I32]);
    b.emit(Inst::Call {
        callee: parts.clone(),
        args: vec![i32c(0)],
        results: vec![],
    });
}

/// After a part's code, in its own nested run: the first `done` parts marked
/// handled, done when the run commits.
pub(crate) fn part_run_close(
    b: &mut FnBuilder,
    commit: &patina_ir::Callee,
    parts: Option<&patina_ir::Callee>,
    done: Local,
) {
    if let Some(parts) = parts {
        b.emit(Inst::Call {
            callee: parts.clone(),
            args: vec![l(done)],
            results: vec![],
        });
    }
    b.call(commit.clone(), vec![], &[ValTy::I32]);
}

/// Who caused a block's run, as [`Glue::run_block_handler`] takes it: nobody (a
/// timer, a catch-up, the mod's own event), a player (a use), or a player when
/// `has` is set (an event that may name one) [B6; blocks-1].
pub enum By {
    Nobody,
    Player([Local; 3]),
    Maybe(Local, [Local; 3]),
}

/// The system that runs a mod's block handlers.
pub const SYSTEM_BLOCKS: &str = "block_events";
/// Its function.
pub const SYSTEM_BLOCKS_FN: &str = "patina.sys.blocks";

/// One block type's handlers, as the block handler system runs them.
pub struct BlockRuns<'a> {
    /// The block's index among the mod's holders.
    pub component: usize,
    /// The type's key (`game:nightbloom`).
    pub key: String,
    /// `on use(player: Player)`, and its label.
    pub on_use: Option<(&'a patina_sema::HandlerSig, u32)>,
    /// Each `on every` ([`BlockTimer`]).
    pub timers: Vec<BlockTimer>,
    /// `on catch_up(missed:, away:)`, and its label.
    pub catch_up: Option<(&'a patina_sema::HandlerSig, u32)>,
    /// Each `on <event>` of an event the block raises on its cells (`emit`): the
    /// handler, its label, and the event's key as the engine says it
    /// (`<mod>:<block>.<event>`) [E8].
    pub events: Vec<(&'a patina_sema::HandlerSig, u32, String)>,
    /// `on placed(by:)`, `on broken(by:)` and `on neighbour_changed(at:, was:,
    /// now:, by:)`, each with its label [B1, B3; blocks-1].
    pub placed: Option<(&'a patina_sema::HandlerSig, u32)>,
    pub broken: Option<(&'a patina_sema::HandlerSig, u32)>,
    pub neighbour: Option<(&'a patina_sema::HandlerSig, u32)>,
    /// `on screen_closed(player:, screen:)`: a screen about one of its cells
    /// closed, and its label [C5; screens-text-1 E3].
    pub screen_closed: Option<(&'a patina_sema::HandlerSig, u32)>,
    /// The components the block needs, kept on its cells [B3; blocks-1b].
    pub held: Vec<HeldNeed>,
}

/// One `on every` of a block, as the block system runs it.
pub struct BlockTimer {
    /// Its timer's key (`<mod>:<name>`).
    pub key: String,
    /// The function its code is (`…#run`).
    pub function: String,
    /// Its label.
    pub label: u32,
    /// The check its code opens with when that reads only the world, made a
    /// function (`…#check`, [`crate::dialect::blocks::world_check`]): asked once for
    /// the type's blocks due in one world in a record, whose code runs only where
    /// it says the code goes on (the engine note of B4).
    pub check: Option<String>,
    /// Its name (the handler's), when the engine holds it in a world where its
    /// check is false (block-timer guards): `block-ticks.pause-in` there, and
    /// `resume-in` once the check, asked again when the engine says the timer
    /// would have run there (`HostEvent::BlockTimerHeld`), lets the code go on.
    /// Never a range timer's.
    pub guard: Option<String>,
}

impl BlockRuns<'_> {
    /// Whether the type hears a placement, a break, a neighbour's change or its
    /// screen's close: record 27's every `what` ([`Glue::block_changes`]).
    pub fn hears_changes(&self) -> bool {
        self.placed.is_some()
            || self.broken.is_some()
            || self.neighbour.is_some()
            || self.screen_closed.is_some()
    }
}

impl Glue<'_> {
    /// The asset id of the block type `key` (its type): asked once and kept in
    /// `kept` (-1 until then).
    pub(crate) fn block_type_id(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        key: &str,
    ) -> Result<Local, String> {
        let name = format!("patina.block.type.{key}");
        if m.function(&name).is_none() {
            let f = self.block_type_fn(m, &name, key)?;
            m.functions.push(f);
        }
        Ok(b.call_fn(&name, vec![], &[ValTy::I32])[0])
    }

    /// `patina.block.type.<key>() -> id`: the asset id of block type `key`, asked
    /// once and kept (-2: the game lacks it).
    fn block_type_fn(&self, m: &mut Module, name: &str, key: &str) -> Result<Function, String> {
        let kept = m.global(-1);
        let key = Self::text(m, key);
        let mut builder = FnBuilder::new(name, vec![], vec![ValTy::I32]);
        let b = &mut builder;
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (asset_id, sig) = self.import(m, &entity_if, "asset-id")?;
        let ret = self.types.result_of(&entity_if, "asset-id")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let (some_po, _) = self
            .types
            .option_payload(&ok.ok_or("`entity.asset-id` gives nothing")?)?;
        let (reg, reg_len) = Self::text(m, BLOCK_REGISTRY);
        let id = b.set(ValTy::I32, Expr::Op(Operand::Global(kept)));
        let unknown = b.bin32(BinOp::Eq, l(id), i32c(-1));
        let mut said = Ok(());
        b.if_(l(unknown), |b| {
            let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
            let args = vec![reg, reg_len, key.0.clone(), key.1.clone(), l(rp)];
            if let Err(e) = self.checked_read(&sig, &args, b) {
                said = Err(e);
            }
            b.emit(Inst::Call {
                callee: asset_id,
                args,
                results: vec![],
            });
            if let Err(e) = self.refuse_unless_ok(b, m, &ret, rp, "a block type was not looked up")
            {
                said = Err(e);
            }
            // A type the game lacks is no type the engine runs code for: -2.
            let some = b.load(MemTy::U8, l(rp), po);
            b.assign(id, Expr::Op(i32c(-2)));
            b.if_(l(some), |b| {
                let v = b.load(MemTy::I32, l(rp), po + some_po);
                b.assign(id, Expr::Op(l(v)));
            });
            b.emit(Inst::SetGlobal(kept, l(id)));
        });
        said?;
        b.ret(vec![l(id)]);
        Ok(builder.finish())
    }

    /// Whether a timer's code goes on at `cell` (of type `ty`), by the world check
    /// it opens with (`check`, [`crate::dialect::blocks::world_check`]): asked in the
    /// cell's world, once for each world in turn (`asked`: whether it was asked
    /// yet, the world's two halves, and what it said), and the answer kept for the
    /// cells after it in that world. A record's cells come in the engine's queue
    /// order, a world's together, so a record is asked once for each world its
    /// cells are in, not once for each cell (the engine note of B4). Every cell's
    /// code still opens with the check, so a cell that goes on reads it again.
    ///
    /// `hold`: on an engine with block-timer guards, `block-ticks.pause-in` and
    /// the timer's name, called where the check returns, so the engine holds the
    /// timer in that world until the check, asked again, lets it go
    /// ([`Glue::held_timer`]).
    #[allow(clippy::too_many_arguments)]
    fn world_check(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        check: &str,
        asked: [Local; 4],
        cell: [Local; 5],
        ty: Local,
        ctx: Local,
        hold: Option<(&patina_ir::Callee, &(Operand, Operand))>,
    ) -> Result<Local, String> {
        let [known, hi, lo, returns] = asked;
        let same_hi = b.bin64(BinOp::Eq, l(cell[0]), l(hi));
        let same_lo = b.bin64(BinOp::Eq, l(cell[1]), l(lo));
        let same = b.bin32(BinOp::And, l(same_hi), l(same_lo));
        let same = b.bin32(BinOp::And, l(same), l(known));
        let new = b.un(UnOp::Eqz, ValTy::I32, l(same));
        let mut said = Ok(());
        b.if_(l(new), |b| {
            let before = match self.enter_cell(m, b, cell, l(ty)) {
                Ok(before) => before,
                Err(e) => {
                    said = Err(e);
                    return;
                }
            };
            let subject = cell_subject(b, cell);
            let r = b.call_fn(check, vec![l(ctx), i64c(0), l(subject)], &[ValTy::I32])[0];
            b.assign(returns, Expr::Op(l(r)));
            let g = self.cell_global(m);
            b.emit(Inst::SetGlobal(g, l(before)));
            if let Some((pause_in, (name, len))) = hold {
                b.if_(l(r), |b| {
                    let args = vec![name.clone(), len.clone(), l(cell[0]), l(cell[1])];
                    b.call(pause_in.clone(), args, &[ValTy::I32]);
                });
            }
            b.assign(known, Expr::Op(i32c(1)));
            b.assign(hi, Expr::Op(l(cell[0])));
            b.assign(lo, Expr::Op(l(cell[1])));
        });
        said?;
        Ok(b.un(UnOp::Eqz, ValTy::I32, l(returns)))
    }

    /// A timer held in world (`hi`, `lo`) would have run there
    /// (`HostEvent::BlockTimerHeld`, block-timer guards): its check (`check`),
    /// asked in that world, and where it now lets the code go on,
    /// `block-ticks.resume-in` (`resume_in`, with the timer's name) so the timer
    /// runs there again. The check reads only the world: the cell it is asked in
    /// is the world's, at no place, of type `ty`, read from no chunk.
    #[allow(clippy::too_many_arguments)]
    fn held_timer(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        check: &str,
        space: (Local, Local),
        ty: Local,
        ctx: Local,
        resume_in: (&patina_ir::Callee, &(Operand, Operand)),
    ) {
        let (hi, lo) = space;
        let g = self.cell_global(m);
        let before = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        let rec = Self::alloc(b, CELL_SIZE.next_multiple_of(8), 8);
        b.store(MemTy::I64, l(rec), CELL_SPACE_HIGH, l(hi));
        b.store(MemTy::I64, l(rec), CELL_SPACE_LOW, l(lo));
        for at in [CELL_X, CELL_Y, CELL_Z, CELL_VALUE, CELL_BY, CELL_BROKEN] {
            b.store(MemTy::I32, l(rec), at, i32c(0));
        }
        b.store(MemTy::I32, l(rec), CELL_TYPE, l(ty));
        b.emit(Inst::SetGlobal(g, l(rec)));
        let zero = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let subject = cell_subject(b, [hi, lo, zero, zero, zero]);
        let r = b.call_fn(check, vec![l(ctx), i64c(0), l(subject)], &[ValTy::I32])[0];
        b.emit(Inst::SetGlobal(g, l(before)));
        let goes = b.un(UnOp::Eqz, ValTy::I32, l(r));
        let (resume_in, (name, len)) = resume_in;
        b.if_(l(goes), |b| {
            let args = vec![name.clone(), len.clone(), l(hi), l(lo)];
            b.call(resume_in.clone(), args, &[ValTy::I32]);
        });
    }

    /// One handler of a block's, on `cell` of type `ty`: the cell entered, the
    /// handler's code (`function`) called with its values, the cell left [B1, B4,
    /// B5].
    #[allow(clippy::too_many_arguments)]
    fn run_block_handler(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        enter: &patina_ir::Callee,
        leave: &patina_ir::Callee,
        function: &str,
        label: u32,
        cell: [Local; 5],
        ty: Local,
        values: Vec<Operand>,
        by: By,
        ctx: Operand,
        was: Option<Local>,
        held: (&[HeldNeed], usize, &[crate::glue::Frame<'_>]),
    ) -> Result<(), String> {
        b.emit(Inst::Call {
            callee: enter.clone(),
            args: vec![i32c(label as i32), i64c(0)],
            results: vec![],
        });
        // Each run draws afresh [T4].
        if let Some(g) = *self.draws.borrow() {
            b.emit(Inst::SetGlobal(g, i32c(0)));
        }
        let before = self.enter_cell(m, b, cell, l(ty))?;
        // A broken block reads as it was, not as what replaced it [B3; blocks-1].
        if let Some(was) = was {
            let g = self.cell_global(m);
            let rec = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
            b.store(MemTy::I32, l(rec), CELL_VALUE, l(was));
            // Its items and coins are what the broken block held [B3].
            b.store(MemTy::I32, l(rec), CELL_BROKEN, i32c(1));
        }
        // The player who caused it: whom `set_block` acts as.
        let (flag, by) = match by {
            By::Nobody => (None, None),
            By::Player(p) => (Some(i32c(1)), Some(p)),
            By::Maybe(has, p) => (Some(l(has)), Some(p)),
        };
        let mut acting = None;
        if let (Some(flag), Some([peer, hi, lo])) = (flag, by) {
            let g = self.cell_global(m);
            let rec = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
            b.store(MemTy::I32, l(rec), CELL_BY, flag.clone());
            b.store(MemTy::I64, l(rec), CELL_PEER, l(peer));
            b.store(MemTy::I64, l(rec), CELL_PLAYER_HIGH, l(hi));
            b.store(MemTy::I64, l(rec), CELL_PLAYER_LOW, l(lo));
            acting = self.set_run_player(m, b, flag, [l(peer), l(hi), l(lo)]);
        }
        // The components it needs, kept on its cell: read before its code, written
        // after it when they changed [B3; blocks-1b].
        let (needs, component, frames) = held;
        let (ctx, started) = if needs.is_empty() {
            (ctx, Vec::new())
        } else {
            self.held_read(m, b, needs, component, frames, ctx, was.is_some())?
        };
        let subject = cell_subject(b, cell);
        let mut args = vec![ctx, i64c(0), l(subject)];
        args.extend(values);
        b.call_fn(function, args, &[]);
        // A broken block's cell holds what replaced it, and its records went with
        // it (its run read them as the engine kept them): nothing is written back.
        if was.is_none() {
            for (h, (fr, sp, sl)) in needs.iter().zip(started) {
                if h.record {
                    self.held_write(m, b, h, fr, sp, sl)?;
                }
            }
        }
        self.restore_run_player(m, b, acting);
        let g = self.cell_global(m);
        b.emit(Inst::SetGlobal(g, l(before)));
        b.emit(Inst::Call {
            callee: leave.clone(),
            args: vec![i64c(0)],
            results: vec![],
        });
        Ok(())
    }

    /// The run's frame table with the frame of each component the block needs: its
    /// cell's record (`world-edit.component-at`, through this tick's drafts), else
    /// the part's starting values. Gives the table and, for each, its frame and the
    /// bytes it started from [B3; blocks-1b].
    ///
    /// In the `on broken` of the block that stood there (`broken`), the record is
    /// the one the block held when it broke, which the engine keeps for that run
    /// (`world-edit.broken-component-at`) [B3]. An engine that keeps none
    /// (no `features.broken_records`) gives the cell's, as before.
    #[allow(clippy::type_complexity, clippy::too_many_arguments)]
    fn held_read(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        needs: &[HeldNeed],
        component: usize,
        frames: &[crate::glue::Frame<'_>],
        ctx: Operand,
        broken: bool,
    ) -> Result<(Operand, Vec<(Local, Local, Local)>), String> {
        let edit = self.edit_if();
        let kept = broken && self.bundle.description.features.get("broken_records") == Some(&true);
        let read = if kept {
            "broken-component-at"
        } else {
            "component-at"
        };
        let (at, sig) = self.import(m, &edit, read)?;
        let ret = self.types.result_of(&edit, read)?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let (opt_po, _) = self
            .types
            .option_payload(&ok.ok_or(format!("`world-edit.{read}` gives nothing"))?)?;
        let top = needs
            .iter()
            .map(|h| h.index)
            .chain([component as u16])
            .max()
            .unwrap_or(0);
        let size = patina_ir::lower::ctx_offset(top) + 8;
        let table = Self::alloc(b, size, 8);
        for k in 0..=top {
            b.store(
                MemTy::I32,
                l(table),
                patina_ir::lower::ctx_offset(k),
                i32c(0),
            );
        }
        // The block's own frame (its settings), when it has one.
        let own = b.set(ValTy::I32, Expr::Op(ctx));
        let own_at = patina_ir::lower::ctx_offset(component as u16);
        b.if_(l(own), |b| {
            let f = b.load(MemTy::I32, l(own), own_at);
            b.store(MemTy::I32, l(table), own_at, l(f));
        });
        let mut out = Vec::new();
        for h in needs {
            let layout = &frames
                .get(h.index as usize)
                .ok_or_else(|| format!("`{}` has no frame", h.name))?
                .layout;
            let size = layout.size.max(8).next_multiple_of(8);
            let fr = Self::alloc(b, size, 8);
            // Only coins, kept in the engine's cells: no record, an empty frame [B3].
            if !h.record {
                for at in (0..size).step_by(8) {
                    b.store(MemTy::I64, l(fr), at, i64c(0));
                }
                b.store(
                    MemTy::I32,
                    l(table),
                    patina_ir::lower::ctx_offset(h.index),
                    l(fr),
                );
                out.push((fr, fr, fr));
                continue;
            }
            let (hi, lo) = self.run_space(m, b);
            let c = b.set(ValTy::I32, Expr::Op(Operand::Global(self.cell_global(m))));
            let (key, key_len) = Self::text(m, &h.key);
            let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
            let mut args = vec![l(hi), l(lo)];
            for at in [CELL_X, CELL_Y, CELL_Z] {
                args.push(l(b.load(MemTy::I32, l(c), at)));
            }
            args.extend([key, key_len, l(rp)]);
            self.checked_read(&sig, &args, b)?;
            b.emit(Inst::Call {
                callee: at.clone(),
                args,
                results: vec![],
            });
            let words = self.edit_words(m);
            self.refuse_saying(
                b,
                m,
                &ret,
                rp,
                &format!("the block's `{}` was not read from its cell", h.name),
                &[],
                words,
            )?;
            let (def, def_len) = (
                Operand::Data(m.data(h.default.clone())),
                i32c(h.default.len() as i32),
            );
            let sp = b.set(ValTy::I32, Expr::Op(def));
            let sl = b.set(ValTy::I32, Expr::Op(def_len));
            let some = b.load(MemTy::U8, l(rp), po);
            b.if_(l(some), |b| {
                let p = b.load(MemTy::I32, l(rp), po + opt_po);
                let n = b.load(MemTy::I32, l(rp), po + opt_po + 4);
                b.assign(sp, Expr::Op(l(p)));
                b.assign(sl, Expr::Op(l(n)));
            });
            b.call_fn(&h.decode, vec![l(sp), l(sl), l(fr)], &[]);
            b.store(
                MemTy::I32,
                l(table),
                patina_ir::lower::ctx_offset(h.index),
                l(fr),
            );
            out.push((fr, sp, sl));
        }
        Ok((l(table), out))
    }

    /// A needed component's frame written back to the cell's record when it differs
    /// from what the run started from (`world-edit.set-component`, as the mod: the
    /// block's own cell) [B3; blocks-1b].
    fn held_write(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        h: &HeldNeed,
        fr: Local,
        sp: Local,
        sl: Local,
    ) -> Result<(), String> {
        let edit = self.edit_if();
        let (set, sig) = self.import(m, &edit, "set-component")?;
        let ret = self.types.result_of(&edit, "set-component")?;
        let actor = self.types.param_of(&edit, "set-component", "actor")?;
        let mod_self = self.types.case(&actor, "mod-self")?;
        let actor_flat = self.types.flat(&actor)?;
        let r = b.call_fn(&h.encode, vec![l(fr)], &[ValTy::I32, ValTy::I32]);
        let (bytes, len) = (r[0], r[1]);
        let same = b.call_fn(
            patina_ir::runtime::STR_EQ,
            vec![l(bytes), l(len), l(sp), l(sl)],
            &[ValTy::I32],
        )[0];
        let changed = b.un(UnOp::Eqz, ValTy::I32, l(same));
        let (hi, lo) = self.run_space(m, b);
        let c = b.set(ValTy::I32, Expr::Op(Operand::Global(self.cell_global(m))));
        let (key, key_len) = Self::text(m, &h.key);
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let mut args = fill(
            vec![i32c(mod_self as i32), i64c(0), i64c(0), i64c(0)],
            &actor_flat,
        );
        args.extend([l(hi), l(lo)]);
        let place: Vec<Local> = [CELL_X, CELL_Y, CELL_Z]
            .iter()
            .map(|at| b.load(MemTy::I32, l(c), *at))
            .collect();
        args.extend(place.iter().map(|v| l(*v)));
        args.extend([key, key_len, l(bytes), l(len), l(rp)]);
        self.checked_read(&sig, &args, b)?;
        let mut failed = Ok(());
        b.if_(l(changed), |b| {
            b.emit(Inst::Call {
                callee: set.clone(),
                args,
                results: vec![],
            });
            let words = self.edit_words(m);
            failed = self.refuse_saying(
                b,
                m,
                &ret,
                rp,
                &format!("the block's `{}` was not kept on its cell", h.name),
                &[],
                words,
            );
        });
        failed
    }

    /// [`SYSTEM_BLOCKS_FN`]`(bundle)`: the block handler system. It takes the mod's
    /// host events and runs, for each, the handlers of the block type it is about,
    /// one cell at a time with the cell as `block`:
    ///
    /// - 27, `BlockEvent`: a player used a cell (`what` is `used`): the type's
    ///   `on use`, with the player [B1];
    /// - 28, `BlockTimerRuns`: one timer's runs this tick: its `on every` on each
    ///   cell [B4];
    /// - 29, `BlockCatchUps`: a type's cells whose chunk came back: its
    ///   `on catch_up`, with its timer's missed runs and the time away [B5];
    /// - 26, `BlockScriptEvent`: an event the mod raised on a cell (`emit` in a
    ///   block): the type's own `on <event>`, with the event's values [E8].
    ///
    /// Each record is a nested run (`journal`), marked handled after its last
    /// cell. Any other record is passed over.
    pub fn block_system(
        &self,
        m: &mut Module,
        runs: &[BlockRuns<'_>],
        frames: &[crate::glue::Frame<'_>],
    ) -> Result<Vec<Function>, String> {
        let v = &self.resolved.version;
        let host_events = format!("manifold:core/host-events@{v}");
        let journal = format!("manifold:core/journal@{v}");
        let diag = format!("manifold:core/diagnostics@{v}");
        let time = format!("manifold:world/world-time@{v}");
        let (take, take_sig) = self.import(m, &host_events, "take-events")?;
        let (handled, _) = self.import(m, &host_events, "handled")?;
        // A timer's record holds every cell due this tick, a catch-up record every
        // cell of a type: each cell runs in its own nested run, marked as a part
        // when it commits, so a failed cell is undone and said alone (D06).
        let parts = if runs
            .iter()
            .any(|r| !r.timers.is_empty() || r.catch_up.is_some())
        {
            Some(self.import(m, &host_events, "handled-parts")?.0)
        } else {
            None
        };
        let (begin, _) = self.import(m, &journal, "begin")?;
        let (commit, _) = self.import(m, &journal, "commit")?;
        let (enter, _) = self.import(m, &diag, "enter")?;
        let (leave, _) = self.import(m, &diag, "leave")?;
        // Block-timer guards: a timer held in a world where its check is false.
        let guarded = runs
            .iter()
            .any(|r| r.timers.iter().any(|t| t.guard.is_some()));
        let guards = if guarded {
            let ticks = format!("manifold:world/block-ticks@{v}");
            let (pause_in, pause_sig) = self.import(m, &ticks, "pause-in")?;
            let (resume_in, resume_sig) = self.import(m, &ticks, "resume-in")?;
            // `(name, len, space high, space low) -> bool`.
            for sig in [&pause_sig, &resume_sig] {
                if sig.params != [ValTy::I32, ValTy::I32, ValTy::I64, ValTy::I64]
                    || sig.results != [ValTy::I32]
                {
                    return Err(format!(
                        "the host's {}#{} changed shape: this compiler's glue does not call it (a compiler bug)",
                        sig.module, sig.name
                    ));
                }
            }
            Some((pause_in, resume_in))
        } else {
            None
        };
        let guard_names: Vec<Vec<Option<(Operand, Operand)>>> = runs
            .iter()
            .map(|r| {
                r.timers
                    .iter()
                    .map(|t| t.guard.as_ref().map(|name| Self::text(m, name)))
                    .collect()
            })
            .collect();
        let catch_ups = runs.iter().any(|r| r.catch_up.is_some());
        let rate = if catch_ups {
            Some(self.import(m, &time, "tick-rate")?.0)
        } else {
            None
        };
        let keys: Vec<(Operand, Operand)> = runs.iter().map(|r| Self::text(m, &r.key)).collect();
        let timer_keys: Vec<Vec<(Operand, Operand)>> = runs
            .iter()
            .map(|r| r.timers.iter().map(|t| Self::text(m, &t.key)).collect())
            .collect();
        let event_keys: Vec<Vec<(Operand, Operand)>> = runs
            .iter()
            .map(|r| r.events.iter().map(|(_, _, k)| Self::text(m, k)).collect())
            .collect();

        let schemas = &self.bundle.schemas;
        let record = schemas.fields("HostEventRecord")?.to_vec();
        let mut skips = patina_link::codec::Skips::new(schemas);
        skips.wanted.insert("HostEvent".into());
        // Walked only for the kinds this system declares (`HostEvent` variants 26
        // to 29, as `lib.rs` declares them): the inbox holds nothing else.
        let declared: std::collections::BTreeSet<u32> = [
            (26, runs.iter().any(|r| !r.events.is_empty())),
            (
                27,
                runs.iter().any(|r| r.on_use.is_some() || r.hears_changes()),
            ),
            (28, runs.iter().any(|r| !r.timers.is_empty())),
            (29, runs.iter().any(|r| r.catch_up.is_some())),
        ]
        .into_iter()
        .filter_map(|(v, heard)| heard.then_some(v))
        .chain(
            self.resolved
                .block_timer_held
                .filter(|_| guarded)
                .map(|(_, v)| v),
        )
        .collect();
        skips.only.insert("HostEvent".into(), declared);
        let mut b = FnBuilder::new(SYSTEM_BLOCKS_FN, vec![ValTy::I32], vec![]);
        let handle = b.param(0);
        b.emit(Inst::SetGlobal(self.bundle_global, l(handle)));
        self.no_timer_runs(&mut b);
        if self.logs_refusals {
            b.call_fn(crate::glue_ext::LOG_REFUSALS, vec![], &[]);
        }
        let te = Self::alloc(&mut b, 8, 4);
        let args = vec![l(te)];
        self.checked(&take_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: take,
            args,
            results: vec![],
        });
        let ptr = b.load(MemTy::I32, l(te), 0);
        let len = b.load(MemTy::I32, l(te), 4);
        let empty = b.un(UnOp::Eqz, ValTy::I32, l(len));
        b.if_(l(empty), |b| b.ret(vec![]));
        let p = b.set(ValTy::I32, Expr::Op(l(ptr)));
        let count = read_varint32(&mut b, p);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        // A string at `p` (advancing it): where its bytes are, and how many.
        let text_at = |b: &mut FnBuilder, p: Local| {
            let n = read_varint32(b, p);
            let at = b.set(ValTy::I32, Expr::Op(l(p)));
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
            (at, n)
        };
        let same = |b: &mut FnBuilder, at: Local, n: Local, key: &(Operand, Operand)| {
            b.call_fn(
                patina_ir::runtime::STR_EQ,
                vec![l(at), l(n), key.0.clone(), key.1.clone()],
                &[ValTy::I32],
            )[0]
        };
        let mut failure: Result<(), String> = Ok(());
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(count));
            b.emit(Inst::BrIf(l(done), 1));
            b.call(begin.clone(), vec![], &[ValTy::I32]);
            for f in &record {
                if f.name != "event" {
                    skips.skip(b, &f.ty, p);
                    continue;
                }
                // Where the next record starts, whatever this one is.
                let at = b.set(ValTy::I32, Expr::Op(l(p)));
                let next = b.call_fn(
                    &patina_link::codec::skip_name("HostEvent"),
                    vec![l(at)],
                    &[ValTy::I32],
                )[0];
                let tag = read_varint32(b, p);
                let is = |b: &mut FnBuilder, k: i32| b.bin32(BinOp::Eq, l(tag), i32c(k));
                // 27: `BlockEvent { space, pos, value, what }`; a use is `what` 3:
                // `{ peer, player, body, body_id }`. A type that hears a placement,
                // a break or a neighbour's change reads every `what`
                // ([`Glue::block_changes`]); a mod with none keeps this walk.
                if runs.iter().any(BlockRuns::hears_changes) {
                    if let Err(e) = self.block_changes(m, b, p, tag, runs, frames, &enter, &leave) {
                        failure = Err(e);
                    }
                } else if runs.iter().any(|r| r.on_use.is_some()) {
                    let used = is(b, 27);
                    b.if_(l(used), |b| {
                        let cell = read_owner_cell(b, p);
                        let value = read_varint32(b, p);
                        let what = read_varint32(b, p);
                        let use_ = b.bin32(BinOp::Eq, l(what), i32c(3));
                        b.if_(l(use_), |b| {
                            let peer = read_varint(b, p);
                            let hi = crate::requests::read_be64(b, p);
                            let lo = crate::requests::read_be64(b, p);
                            let body = read_varint(b, p);
                            let body_id = read_varint(b, p);
                            let ty = match self.value_call(m, b, "type-of", vec![l(value)], "type")
                            {
                                Ok((tp, tpo)) => b.load(MemTy::I32, l(tp), tpo),
                                Err(e) => {
                                    failure = Err(e);
                                    return;
                                }
                            };
                            for (k, r) in runs.iter().enumerate() {
                                let Some((h, label)) = r.on_use else { continue };
                                let id = match self.block_type_id(m, b, &runs[k].key) {
                                    Ok(id) => id,
                                    Err(e) => {
                                        failure = Err(e);
                                        return;
                                    }
                                };
                                let ours = b.bin32(BinOp::Eq, l(ty), l(id));
                                b.if_(l(ours), |b| {
                                    let ctx = match self.block_ctx(m, b, frames, r.component) {
                                        Ok(ctx) => ctx,
                                        Err(e) => {
                                            failure = Err(e);
                                            return;
                                        }
                                    };
                                    let player = if h.params.is_empty() {
                                        vec![]
                                    } else {
                                        vec![l(peer), l(hi), l(lo), l(body), l(body_id)]
                                    };
                                    if let Err(e) = self.run_block_handler(
                                        m,
                                        b,
                                        &enter,
                                        &leave,
                                        &h.qualified,
                                        label,
                                        cell,
                                        ty,
                                        player,
                                        By::Player([peer, hi, lo]),
                                        ctx,
                                        None,
                                        (&r.held, r.component, frames),
                                    ) {
                                        failure = Err(e);
                                    }
                                });
                            }
                        });
                    });
                }
                // 26: `BlockScriptEvent { space, pos, block_type, key, args, public }`:
                // heard by the handlers of the type that held the cell when it was
                // raised.
                if runs.iter().any(|r| !r.events.is_empty()) {
                    let raised = is(b, 26);
                    b.if_(l(raised), |b| {
                        let cell = read_owner_cell(b, p);
                        let ty = read_varint32(b, p);
                        let (kp, kn) = text_at(b, p);
                        let (vp, _) = text_at(b, p);
                        for (k, r) in runs.iter().enumerate() {
                            for (e, (h, label, _)) in r.events.iter().enumerate() {
                                let this = same(b, kp, kn, &event_keys[k][e]);
                                b.if_(l(this), |b| {
                                    let id = match self.block_type_id(m, b, &r.key) {
                                        Ok(id) => id,
                                        Err(e) => {
                                            failure = Err(e);
                                            return;
                                        }
                                    };
                                    let ours = b.bin32(BinOp::Eq, l(ty), l(id));
                                    b.if_(l(ours), |b| {
                                        let ctx = match self.block_ctx(m, b, frames, r.component) {
                                            Ok(ctx) => ctx,
                                            Err(e) => {
                                                failure = Err(e);
                                                return;
                                            }
                                        };
                                        // Its values, read from their bytes in the
                                        // handler's order.
                                        let q = b.set(ValTy::I32, Expr::Op(l(vp)));
                                        let mut values = Vec::new();
                                        for param in &h.params {
                                            let outs: Vec<Local> = patina_ir::lower::flat(param.ty)
                                                .into_iter()
                                                .map(|t| b.local(t))
                                                .collect();
                                            patina_link::wire::decode(
                                                b, param.ty, &outs, &mut 0, q,
                                            );
                                            values.extend(outs.into_iter().map(l));
                                        }
                                        if let Err(e) = self.run_block_handler(
                                            m,
                                            b,
                                            &enter,
                                            &leave,
                                            &h.qualified,
                                            *label,
                                            cell,
                                            ty,
                                            values,
                                            By::Nobody,
                                            ctx,
                                            None,
                                            (&r.held, r.component, frames),
                                        ) {
                                            failure = Err(e);
                                        }
                                    });
                                });
                            }
                        }
                    });
                }
                // 28: `BlockTimerRuns { timer, runs: [{ space, pos, value }] }`.
                if runs.iter().any(|r| !r.timers.is_empty()) {
                    let timed = is(b, 28);
                    b.if_(l(timed), |b| {
                        let (name, n) = text_at(b, p);
                        for (k, r) in runs.iter().enumerate() {
                            for (t, timer) in r.timers.iter().enumerate() {
                                let this = same(b, name, n, &timer_keys[k][t]);
                                b.if_(l(this), |b| {
                                    let id = match self.block_type_id(m, b, &runs[k].key) {
                                        Ok(id) => id,
                                        Err(e) => {
                                            failure = Err(e);
                                            return;
                                        }
                                    };
                                    // Its settings, once for the batch.
                                    let ctx = match self.block_ctx(m, b, frames, r.component) {
                                        Ok(ctx) => ctx,
                                        Err(e) => {
                                            failure = Err(e);
                                            return;
                                        }
                                    };
                                    let ctx = b.set(ValTy::I32, Expr::Op(ctx));
                                    let cells = read_varint32(b, p);
                                    let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
                                    // The world its check was last asked in, and what
                                    // it said (`returns`: the code returns there).
                                    let asked = timer.check.as_ref().map(|_| {
                                        [
                                            b.set(ValTy::I32, Expr::Op(i32c(0))),
                                            b.set(ValTy::I64, Expr::Op(i64c(0))),
                                            b.set(ValTy::I64, Expr::Op(i64c(0))),
                                            b.set(ValTy::I32, Expr::Op(i32c(0))),
                                        ]
                                    });
                                    part_runs_open(b, &commit, parts.as_ref());
                                    b.loop_(|b| {
                                        let done = b.bin32(BinOp::GeS, l(j), l(cells));
                                        b.emit(Inst::BrIf(l(done), 1));
                                        b.assign(
                                            j,
                                            Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)),
                                        );
                                        let cell = read_owner_cell(b, p);
                                        read_varint(b, p);
                                        b.call(begin.clone(), vec![], &[ValTy::I32]);
                                        let hold = guards
                                            .as_ref()
                                            .zip(guard_names[k][t].as_ref())
                                            .map(|((pause_in, _), name)| (pause_in, name));
                                        let goes = match (&timer.check, asked) {
                                            (Some(check), Some(asked)) => {
                                                match self.world_check(
                                                    m, b, check, asked, cell, id, ctx, hold,
                                                ) {
                                                    Ok(goes) => Some(goes),
                                                    Err(e) => {
                                                        failure = Err(e);
                                                        return;
                                                    }
                                                }
                                            }
                                            _ => None,
                                        };
                                        let mut run = |b: &mut FnBuilder| {
                                            if let Err(e) = self.run_block_handler(
                                                m,
                                                b,
                                                &enter,
                                                &leave,
                                                &timer.function,
                                                timer.label,
                                                cell,
                                                id,
                                                vec![],
                                                By::Nobody,
                                                l(ctx),
                                                None,
                                                (&r.held, r.component, frames),
                                            ) {
                                                failure = Err(e);
                                            }
                                        };
                                        match goes {
                                            Some(goes) => b.if_(l(goes), |b| run(b)),
                                            None => run(b),
                                        }
                                        part_run_close(b, &commit, parts.as_ref(), j);
                                        b.emit(Inst::Br(0));
                                    });
                                    b.call(begin.clone(), vec![], &[ValTy::I32]);
                                });
                            }
                        }
                    });
                }
                // `BlockTimerHeld { timer, space }` (block-timer guards, 34): the
                // timer, held in that world, would have run there; its check is
                // asked again in it.
                if let (Some((_, resume_in)), Some((_, held))) =
                    (&guards, self.resolved.block_timer_held)
                {
                    let is_held = is(b, held as i32);
                    b.if_(l(is_held), |b| {
                        let (name, n) = text_at(b, p);
                        let hi = crate::requests::read_be64(b, p);
                        let lo = crate::requests::read_be64(b, p);
                        for (k, r) in runs.iter().enumerate() {
                            for (t, timer) in r.timers.iter().enumerate() {
                                let (Some(check), Some(guard)) =
                                    (&timer.check, guard_names[k][t].as_ref())
                                else {
                                    continue;
                                };
                                let this = same(b, name, n, &timer_keys[k][t]);
                                b.if_(l(this), |b| {
                                    let id = match self.block_type_id(m, b, &runs[k].key) {
                                        Ok(id) => id,
                                        Err(e) => {
                                            failure = Err(e);
                                            return;
                                        }
                                    };
                                    let ctx = match self.block_ctx(m, b, frames, r.component) {
                                        Ok(ctx) => b.set(ValTy::I32, Expr::Op(ctx)),
                                        Err(e) => {
                                            failure = Err(e);
                                            return;
                                        }
                                    };
                                    self.held_timer(
                                        m,
                                        b,
                                        check,
                                        (hi, lo),
                                        id,
                                        ctx,
                                        (resume_in, guard),
                                    );
                                });
                            }
                        }
                    });
                }
                // 29: `BlockCatchUps { block_type, calls: [{ space, pos, value,
                // away, missed: [(timer, runs)] }] }`.
                if let Some(rate) = &rate {
                    let caught = is(b, 29);
                    b.if_(l(caught), |b| {
                        let (name, n) = text_at(b, p);
                        for (k, r) in runs.iter().enumerate() {
                            let Some((h, label)) = r.catch_up else {
                                continue;
                            };
                            let this = same(b, name, n, &keys[k]);
                            b.if_(l(this), |b| {
                                let id = match self.block_type_id(m, b, &runs[k].key) {
                                    Ok(id) => id,
                                    Err(e) => {
                                        failure = Err(e);
                                        return;
                                    }
                                };
                                let ctx = match self.block_ctx(m, b, frames, r.component) {
                                    Ok(ctx) => ctx,
                                    Err(e) => {
                                        failure = Err(e);
                                        return;
                                    }
                                };
                                let ctx = b.set(ValTy::I32, Expr::Op(ctx));
                                let per_second = b.call(rate.clone(), vec![], &[ValTy::I32])[0];
                                let per_second = b.un(UnOp::ExtendU, ValTy::I32, l(per_second));
                                let per_second = b.un(UnOp::I64ToF64, ValTy::I64, l(per_second));
                                let calls = read_varint32(b, p);
                                let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
                                part_runs_open(b, &commit, parts.as_ref());
                                b.loop_(|b| {
                                    let done = b.bin32(BinOp::GeS, l(j), l(calls));
                                    b.emit(Inst::BrIf(l(done), 1));
                                    b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
                                    b.call(begin.clone(), vec![], &[ValTy::I32]);
                                    let cell = read_owner_cell(b, p);
                                    read_varint(b, p);
                                    let away = read_varint(b, p);
                                    // Its own timer's missed runs, by the timer's key.
                                    let missed = b.set(ValTy::I64, Expr::Op(i64c(0)));
                                    let timers = read_varint32(b, p);
                                    let t = b.set(ValTy::I32, Expr::Op(i32c(0)));
                                    b.loop_(|b| {
                                        let done = b.bin32(BinOp::GeS, l(t), l(timers));
                                        b.emit(Inst::BrIf(l(done), 1));
                                        b.assign(
                                            t,
                                            Expr::Bin(BinOp::Add, ValTy::I32, l(t), i32c(1)),
                                        );
                                        let (tn, tl) = text_at(b, p);
                                        let runs_missed = read_varint(b, p);
                                        if let Some(own) = timer_keys[k].first() {
                                            let mine = same(b, tn, tl, own);
                                            b.if_(l(mine), |b| {
                                                b.assign(missed, Expr::Op(l(runs_missed)))
                                            });
                                        }
                                        b.emit(Inst::Br(0));
                                    });
                                    let ticks = b.un(UnOp::I64ToF64, ValTy::I64, l(away));
                                    let secs = b.set(
                                        ValTy::F64,
                                        Expr::Bin(BinOp::DivS, ValTy::F64, l(ticks), l(per_second)),
                                    );
                                    let values: Vec<Operand> = h
                                        .params
                                        .iter()
                                        .map(|p| if p.name == "away" { l(secs) } else { l(missed) })
                                        .collect();
                                    if let Err(e) = self.run_block_handler(
                                        m,
                                        b,
                                        &enter,
                                        &leave,
                                        &h.qualified,
                                        label,
                                        cell,
                                        id,
                                        values,
                                        By::Nobody,
                                        l(ctx),
                                        None,
                                        (&r.held, r.component, frames),
                                    ) {
                                        failure = Err(e);
                                    }
                                    part_run_close(b, &commit, parts.as_ref(), j);
                                    b.emit(Inst::Br(0));
                                });
                                b.call(begin.clone(), vec![], &[ValTy::I32]);
                            });
                        }
                    });
                }
                b.assign(p, Expr::Op(l(next)));
            }
            b.emit(Inst::Call {
                callee: handled.clone(),
                args: vec![i32c(1)],
                results: vec![],
            });
            b.call(commit.clone(), vec![], &[ValTy::I32]);
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        failure?;
        b.ret(vec![]);
        let mut out = skips.finish()?;
        out.push(b.finish());
        Ok(out)
    }
}

/// `(value) -> (key, len)`: a block value's type's key [B1; blocks-1].
pub const KEY_OF: &str = "patina.block.key_of";

impl Glue<'_> {
    /// [`KEY_OF`]: a block value's type (`block-values.type-of`) and the type's
    /// key (`entity.asset-key` under `manifold:block`), as `world.block_at` gives
    /// it.
    pub(crate) fn key_of_fn(&self, m: &mut Module) -> Result<Function, String> {
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (asset_key, key_sig) = self.import(m, &entity_if, "asset-key")?;
        let key_ret = self.types.result_of(&entity_if, "asset-key")?;
        let (kpo, kok, _) = self.types.result_payload(&key_ret)?;
        let (some_po, _) = self
            .types
            .option_payload(&kok.ok_or("asset-key gives nothing")?)?;
        let (reg, reg_len) = Self::text(m, BLOCK_REGISTRY);
        let (lacks, lacks_len) = Self::text(m, "the game has no key for a block beside it");
        let mut b = FnBuilder::new(KEY_OF, vec![ValTy::I32], vec![ValTy::I32, ValTy::I32]);
        let value = b.param(0);
        let (tp, tpo) = self.value_call(m, &mut b, "type-of", vec![l(value)], "type")?;
        let ty = b.load(MemTy::I32, l(tp), tpo);
        let kp = Self::alloc(&mut b, self.types.size(&key_ret).max(16), 8);
        let args = vec![reg, reg_len, l(ty), l(kp)];
        self.checked_read(&key_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: asset_key,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &key_ret, kp, "the block's type was not named")?;
        let some = b.load(MemTy::U8, l(kp), kpo);
        let missing = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(missing), |b| {
            b.call_fn(FAIL_HERE, vec![lacks.clone(), lacks_len.clone()], &[]);
        });
        let p = b.load(MemTy::I32, l(kp), kpo + some_po);
        let n = b.load(MemTy::I32, l(kp), kpo + some_po + 4);
        b.ret(vec![l(p), l(n)]);
        Ok(b.finish())
    }

    /// Record 27 (`BlockEvent { space, pos, value, what }`) for a mod whose block
    /// types hear a placement, a break or a neighbour's change [B1, B3; blocks-1]:
    /// `what` 0 `Placed { old, by }`, 1 `Broken { new, by }`, 2
    /// `NeighbourChanged { neighbour, old, new, by }`, 3 `Used { peer, player,
    /// body, body_id }`, 4 `ScreenClosed { peer, player, screen, reason }` (its
    /// handler is given the player, found again by their lasting id, and the
    /// screen's key; its run acts as the mod, as a component's close does);
    /// `by` an `Option<BlockActorWire>`, a player (0: `{ peer,
    /// player, body }`) or an entity (1: `{ entity }`). The value's type picks the
    /// handlers. A player who did it is the handler's `by` (found again by their
    /// connection: one gone by now is none), and the run's edits act as them.
    #[allow(clippy::too_many_arguments)]
    fn block_changes(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        p: Local,
        tag: Local,
        runs: &[BlockRuns<'_>],
        frames: &[crate::glue::Frame<'_>],
        enter: &patina_ir::Callee,
        leave: &patina_ir::Callee,
    ) -> Result<(), String> {
        if runs.iter().any(|r| r.neighbour.is_some()) && m.function(KEY_OF).is_none() {
            let f = self.key_of_fn(m)?;
            m.functions.push(f);
        }
        if m.function(crate::tasks::FIND_BODY).is_none() {
            let f = self.find_body(m)?;
            m.functions.push(f);
        }
        let mut failure: Result<(), String> = Ok(());
        let here = b.bin32(BinOp::Eq, l(tag), i32c(27));
        b.if_(l(here), |b| {
            let cell = read_owner_cell(b, p);
            let value = read_varint32(b, p);
            let what = read_varint32(b, p);
            let ty = match self.value_call(m, b, "type-of", vec![l(value)], "type") {
                Ok((tp, tpo)) => b.load(MemTy::I32, l(tp), tpo),
                Err(e) => {
                    failure = Err(e);
                    return;
                }
            };
            // Who did it: `Player?`'s values, and the player's for the run's edits.
            let has = b.set(ValTy::I32, Expr::Op(i32c(0)));
            let who: [Local; 5] = std::array::from_fn(|_| b.set(ValTy::I64, Expr::Op(i64c(0))));
            let read_by = |b: &mut FnBuilder| {
                let some = b.load(MemTy::U8, l(p), 0);
                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
                b.if_(l(some), |b| {
                    let actor = read_varint32(b, p);
                    let player = b.un(UnOp::Eqz, ValTy::I32, l(actor));
                    b.if_else(
                        l(player),
                        |b| {
                            let peer = read_varint(b, p);
                            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(16)));
                            read_varint(b, p);
                            let found = b.call_fn(
                                crate::tasks::FIND_BODY,
                                vec![l(peer)],
                                &[ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I64],
                            );
                            b.assign(has, Expr::Op(l(found[0])));
                            b.assign(who[0], Expr::Op(l(peer)));
                            for k in 1..5 {
                                b.assign(who[k], Expr::Op(l(found[k])));
                            }
                        },
                        |b| {
                            read_varint(b, p);
                        },
                    );
                });
            };
            let by_values = |n: usize| -> Vec<Operand> {
                let mut v = vec![l(has)];
                v.extend(who.iter().map(|w| l(*w)));
                v.truncate(n);
                v
            };
            // The handler of `what` code `code`: placed, broken, neighbour, used,
            // screen closed.
            fn pick<'a>(
                r: &BlockRuns<'a>,
                code: u32,
            ) -> Option<(&'a patina_sema::HandlerSig, u32)> {
                match code {
                    0 => r.placed,
                    1 => r.broken,
                    2 => r.neighbour,
                    3 => r.on_use,
                    _ => r.screen_closed,
                }
            }
            for code in 0..5u32 {
                if !runs.iter().any(|r| pick(r, code).is_some()) {
                    continue;
                }
                let this = b.bin32(BinOp::Eq, l(what), i32c(code as i32));
                b.if_(l(this), |b| {
                    // The kind's own values, then who did it.
                    let mut at = None;
                    let mut was_now = None;
                    let mut used = None;
                    let mut closed = None;
                    match code {
                        0 | 1 => {
                            read_varint32(b, p);
                            read_by(b);
                        }
                        2 => {
                            let mut place = [p; 3];
                            for v in &mut place {
                                let u = read_varint(b, p);
                                let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
                                let bit = b.bin64(BinOp::And, l(u), i64c(1));
                                let neg = b.bin64(BinOp::Sub, i64c(0), l(bit));
                                let x = b.bin64(BinOp::Xor, l(half), l(neg));
                                // An `i32` place, as an `i64` whole number.
                                let w = b.un(UnOp::Wrap, ValTy::I64, l(x));
                                *v = b.un(UnOp::ExtendS, ValTy::I32, l(w));
                            }
                            at = Some(place);
                            let old = read_varint32(b, p);
                            let new = read_varint32(b, p);
                            was_now = Some((old, new));
                            read_by(b);
                        }
                        3 => {
                            let peer = read_varint(b, p);
                            let hi = crate::requests::read_be64(b, p);
                            let lo = crate::requests::read_be64(b, p);
                            let body = read_varint(b, p);
                            let body_id = read_varint(b, p);
                            used = Some([peer, hi, lo, body, body_id]);
                        }
                        _ => {
                            // `{ peer, player, screen, reason }`: the player as they
                            // are now (their body, when they are here) and the key.
                            let peer = read_varint(b, p);
                            let hi = crate::requests::read_be64(b, p);
                            let lo = crate::requests::read_be64(b, p);
                            let n = read_varint32(b, p);
                            let key = b.set(ValTy::I32, Expr::Op(l(p)));
                            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
                            // `reason`, one byte.
                            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
                            let found = b.call_fn(
                                patina_ir::lower::task_rt::PLAYER_AGAIN,
                                vec![l(hi), l(lo)],
                                &[ValTy::I64, ValTy::I64, ValTy::I64],
                            );
                            closed = Some(([peer, hi, lo, found[1], found[2]], key, n));
                        }
                    }
                    for (k, r) in runs.iter().enumerate() {
                        let Some((h, label)) = pick(r, code) else {
                            continue;
                        };
                        let id = match self.block_type_id(m, b, &runs[k].key) {
                            Ok(id) => id,
                            Err(e) => {
                                failure = Err(e);
                                return;
                            }
                        };
                        let ours = b.bin32(BinOp::Eq, l(ty), l(id));
                        b.if_(l(ours), |b| {
                            let ctx = match self.block_ctx(m, b, frames, r.component) {
                                Ok(ctx) => ctx,
                                Err(e) => {
                                    failure = Err(e);
                                    return;
                                }
                            };
                            let n = h.params.len();
                            let (values, by) = match (code, used, at, was_now) {
                                (4, ..) => {
                                    let mut v: Vec<Operand> = Vec::new();
                                    if let Some((player, key, n_key)) = closed {
                                        if n > 0 {
                                            v.extend(player.iter().map(|x| l(*x)));
                                        }
                                        if n > 1 {
                                            v.extend([l(key), l(n_key)]);
                                        }
                                    }
                                    (v, By::Nobody)
                                }
                                (3, Some(u), ..) => {
                                    let v = if n == 0 {
                                        vec![]
                                    } else {
                                        u.iter().map(|x| l(*x)).collect()
                                    };
                                    (v, By::Player([u[0], u[1], u[2]]))
                                }
                                (2, _, Some(place), Some((old, new))) => {
                                    let mut v: Vec<Operand> = Vec::new();
                                    if n > 0 {
                                        v.extend(place.iter().map(|x| l(*x)));
                                    }
                                    for (j, value) in [(1, old), (2, new)] {
                                        if n > j {
                                            let key = b.call_fn(
                                                KEY_OF,
                                                vec![l(value)],
                                                &[ValTy::I32, ValTy::I32],
                                            );
                                            v.extend(key.iter().map(|x| l(*x)));
                                        }
                                    }
                                    if n > 3 {
                                        v.extend(by_values(6));
                                    }
                                    (v, By::Maybe(has, [who[0], who[1], who[2]]))
                                }
                                _ => {
                                    let v = if n > 0 { by_values(6) } else { vec![] };
                                    (v, By::Maybe(has, [who[0], who[1], who[2]]))
                                }
                            };
                            if let Err(e) = self.run_block_handler(
                                m,
                                b,
                                enter,
                                leave,
                                &h.qualified,
                                label,
                                cell,
                                ty,
                                values,
                                by,
                                ctx,
                                // A broken block reads as it was.
                                (code == 1).then_some(value),
                                (&r.held, r.component, frames),
                            ) {
                                failure = Err(e);
                            }
                        });
                    }
                });
            }
        });
        failure
    }
}

/// `(text, len) -> i64`: a whole number written in decimal (`-12`).
pub const TEXT_INT: &str = "patina.text.int";
/// `(text, len) -> f64`: a number written in decimal (`480.0`, `-1.5e2`).
pub const TEXT_FLOAT: &str = "patina.text.float";

/// The function that reads block `name`'s settings: `() -> ctx`.
pub fn block_settings_name(name: &str) -> String {
    format!("patina.block.settings.{name}")
}

/// The digit at `p + i`, and whether it is one.
fn digit_at(b: &mut FnBuilder, p: Local, i: Local) -> (Local, Local) {
    let at = b.bin32(BinOp::Add, l(p), l(i));
    let c = b.load(MemTy::U8, l(at), 0);
    let d = b.bin32(BinOp::Sub, l(c), i32c(i32::from(b'0')));
    let is = b.bin32(BinOp::LtU, l(d), i32c(10));
    (d, is)
}

/// [`TEXT_INT`].
pub(crate) fn text_int_fn() -> Function {
    let mut b = FnBuilder::new(TEXT_INT, vec![ValTy::I32, ValTy::I32], vec![ValTy::I64]);
    let (p, n) = (b.param(0), b.param(1));
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let neg = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let v = b.set(ValTy::I64, Expr::Op(i64c(0)));
    let any = b.bin32(BinOp::GtS, l(n), i32c(0));
    b.if_(l(any), |b| {
        let c = b.load(MemTy::U8, l(p), 0);
        let minus = b.bin32(BinOp::Eq, l(c), i32c(i32::from(b'-')));
        b.if_(l(minus), |b| {
            b.assign(neg, Expr::Op(i32c(1)));
            b.assign(i, Expr::Op(i32c(1)));
        });
    });
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let (d, is) = digit_at(b, p, i);
        let not = b.un(UnOp::Eqz, ValTy::I32, l(is));
        b.emit(Inst::BrIf(l(not), 1));
        let ten = b.bin64(BinOp::Mul, l(v), i64c(10));
        let d = b.un(UnOp::ExtendU, ValTy::I32, l(d));
        b.assign(v, Expr::Bin(BinOp::Add, ValTy::I64, l(ten), l(d)));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    b.if_(l(neg), |b| {
        b.assign(v, Expr::Bin(BinOp::Sub, ValTy::I64, i64c(0), l(v)))
    });
    b.ret(vec![l(v)]);
    b.finish()
}

/// [`TEXT_FLOAT`]: its digits as a whole number, then scaled once by the power
/// of ten its point and exponent say.
pub(crate) fn text_float_fn() -> Function {
    let mut b = FnBuilder::new(TEXT_FLOAT, vec![ValTy::I32, ValTy::I32], vec![ValTy::F64]);
    let (p, n) = (b.param(0), b.param(1));
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let neg = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let mant = b.set(ValTy::I64, Expr::Op(i64c(0)));
    let scale = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let point = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let any = b.bin32(BinOp::GtS, l(n), i32c(0));
    b.if_(l(any), |b| {
        let c = b.load(MemTy::U8, l(p), 0);
        let minus = b.bin32(BinOp::Eq, l(c), i32c(i32::from(b'-')));
        b.if_(l(minus), |b| {
            b.assign(neg, Expr::Op(i32c(1)));
            b.assign(i, Expr::Op(i32c(1)));
        });
    });
    // The digits, and the point among them.
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let at = b.bin32(BinOp::Add, l(p), l(i));
        let c = b.load(MemTy::U8, l(at), 0);
        let dot = b.bin32(BinOp::Eq, l(c), i32c(i32::from(b'.')));
        b.if_(l(dot), |b| {
            b.assign(point, Expr::Op(i32c(1)));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(1));
        });
        let (d, is) = digit_at(b, p, i);
        let not = b.un(UnOp::Eqz, ValTy::I32, l(is));
        b.emit(Inst::BrIf(l(not), 1));
        let ten = b.bin64(BinOp::Mul, l(mant), i64c(10));
        let d = b.un(UnOp::ExtendU, ValTy::I32, l(d));
        b.assign(mant, Expr::Bin(BinOp::Add, ValTy::I64, l(ten), l(d)));
        b.if_(l(point), |b| {
            b.assign(scale, Expr::Bin(BinOp::Sub, ValTy::I32, l(scale), i32c(1)))
        });
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    // An exponent: `e`, a sign, digits.
    let more = b.bin32(BinOp::LtS, l(i), l(n));
    b.if_(l(more), |b| {
        let at = b.bin32(BinOp::Add, l(p), l(i));
        let c = b.load(MemTy::U8, l(at), 0);
        let lower = b.bin32(BinOp::Or, l(c), i32c(0x20));
        let e = b.bin32(BinOp::Eq, l(lower), i32c(i32::from(b'e')));
        b.if_(l(e), |b| {
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            let rest = b.bin32(BinOp::Sub, l(n), l(i));
            let start = b.bin32(BinOp::Add, l(p), l(i));
            let exp = b.call_fn(TEXT_INT, vec![l(start), l(rest)], &[ValTy::I64])[0];
            let plus = b.load(MemTy::U8, l(start), 0);
            let plus = b.bin32(BinOp::Eq, l(plus), i32c(i32::from(b'+')));
            b.if_(l(plus), |b| {
                let s1 = b.bin32(BinOp::Add, l(start), i32c(1));
                let r1 = b.bin32(BinOp::Sub, l(rest), i32c(1));
                let x = b.call_fn(TEXT_INT, vec![l(s1), l(r1)], &[ValTy::I64])[0];
                b.assign(exp, Expr::Op(l(x)));
            });
            let exp = b.un(UnOp::Wrap, ValTy::I64, l(exp));
            b.assign(scale, Expr::Bin(BinOp::Add, ValTy::I32, l(scale), l(exp)));
        });
    });
    let v = b.un(UnOp::I64ToF64, ValTy::I64, l(mant));
    let pow = b.set(ValTy::F64, Expr::Op(Operand::F64(1.0f64.to_bits())));
    let k = b.set(ValTy::I32, Expr::Op(l(scale)));
    let down = b.bin32(BinOp::LtS, l(k), i32c(0));
    b.if_(l(down), |b| {
        b.assign(k, Expr::Bin(BinOp::Sub, ValTy::I32, i32c(0), l(k)))
    });
    b.loop_(|b| {
        let done = b.bin32(BinOp::LeS, l(k), i32c(0));
        b.emit(Inst::BrIf(l(done), 1));
        b.assign(
            pow,
            Expr::Bin(
                BinOp::Mul,
                ValTy::F64,
                l(pow),
                Operand::F64(10.0f64.to_bits()),
            ),
        );
        b.assign(k, Expr::Bin(BinOp::Sub, ValTy::I32, l(k), i32c(1)));
        b.emit(Inst::Br(0));
    });
    let out = b.set(ValTy::F64, Expr::Op(l(v)));
    b.if_else(
        l(down),
        |b| b.assign(out, Expr::Bin(BinOp::DivS, ValTy::F64, l(v), l(pow))),
        |b| b.assign(out, Expr::Bin(BinOp::Mul, ValTy::F64, l(v), l(pow))),
    );
    b.if_(l(neg), |b| {
        b.assign(out, Expr::Un(UnOp::FNeg, ValTy::F64, l(out)))
    });
    b.ret(vec![l(out)]);
    b.finish()
}

impl Glue<'_> {
    /// The context a run of a block's code is given: a table holding, at the
    /// block's place, a frame of its settings, read once here for the runs it is
    /// handed to (`kind-settings.of`) [B1]. 0 for a block with no settings: its
    /// code reads no frame.
    pub(crate) fn block_ctx(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        frames: &[crate::glue::Frame<'_>],
        component: usize,
    ) -> Result<Operand, String> {
        let c = frames[component].component;
        if c.settings.is_empty() || !self.settings_read.contains(&component) {
            return Ok(i32c(0));
        }
        let name = block_settings_name(&c.name);
        if m.function(&name).is_none() {
            let f = self.block_settings_fn(m, &frames[component], component)?;
            m.functions.push(f);
        }
        Ok(l(b.call_fn(&name, vec![], &[ValTy::I32])[0]))
    }

    /// [`block_settings_name`]: `kind-settings.of("manifold:block", key)`, a
    /// postcard list of each declared setting's name and its value as RON text,
    /// in the order the mod declared them, defaults filled. Each value is read as
    /// its setting's type into the block's frame, at the setting's slot.
    fn block_settings_fn(
        &self,
        m: &mut Module,
        frame: &crate::glue::Frame<'_>,
        component: usize,
    ) -> Result<Function, String> {
        let c = frame.component;
        let key = c
            .block()
            .and_then(|b| b.def.as_ref())
            .map(|d| d.key.clone())
            .ok_or_else(|| format!("the block `{}` has no definition", c.name))?;
        let iface = format!("manifold:storage/kind-settings@{}", self.resolved.version);
        let (of, sig) = self.import(m, &iface, "of")?;
        let ret = self.types.result_of(&iface, "of")?;
        let (opt_po, _) = self.types.option_payload(&ret)?;
        let (reg, reg_len) = Self::text(m, BLOCK_REGISTRY);
        let (key_at, key_len) = Self::text(m, &key);
        let (none, none_len) = Self::text(
            m,
            &format!(
                "the game gives `{}` no settings: its mod declares none for its kind",
                c.name
            ),
        );
        let (odd, odd_len) = Self::text(
            m,
            &format!(
                "the game's settings for `{}` are not the ones its script declares",
                c.name
            ),
        );
        if m.function(TEXT_INT).is_none() {
            m.functions.push(text_int_fn());
        }
        if m.function(TEXT_FLOAT).is_none() {
            m.functions.push(text_float_fn());
        }
        let mut b = FnBuilder::new(block_settings_name(&c.name), vec![], vec![ValTy::I32]);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![reg, reg_len, key_at, key_len, l(rp)];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: of,
            args,
            results: vec![],
        });
        let some = b.load(MemTy::U8, l(rp), 0);
        let missing = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(missing), |b| {
            b.call_fn(FAIL_HERE, vec![none.clone(), none_len.clone()], &[]);
        });
        let ptr = b.load(MemTy::I32, l(rp), opt_po);
        let p = b.set(ValTy::I32, Expr::Op(l(ptr)));
        let count = read_varint32(&mut b, p);
        let wrong = b.bin32(BinOp::Ne, l(count), i32c(c.settings.len() as i32));
        b.if_(l(wrong), |b| {
            b.call_fn(FAIL_HERE, vec![odd.clone(), odd_len.clone()], &[]);
        });
        let fr = Self::alloc(&mut b, frame.layout.size.max(8), 8);
        let ctx_at = patina_ir::lower::ctx_offset(component as u16);
        let ctx = Self::alloc(&mut b, ctx_at + 8, 8);
        b.store(MemTy::I32, l(ctx), ctx_at, l(fr));
        for (i, s) in c.settings.iter().enumerate() {
            // (name, value): the name is the declaration's, in its order.
            let n = read_varint32(&mut b, p);
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
            let vl = read_varint32(&mut b, p);
            let vp = b.set(ValTy::I32, Expr::Op(l(p)));
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(vl)));
            let slot = frame.layout.setting(i);
            match patina_ir::frame::stored(s.ty) {
                patina_ir::frame::Stored::I64 => {
                    let v = b.call_fn(TEXT_INT, vec![l(vp), l(vl)], &[ValTy::I64])[0];
                    b.store(MemTy::I64, l(fr), slot.offset, l(v));
                }
                patina_ir::frame::Stored::F64 => {
                    let v = b.call_fn(TEXT_FLOAT, vec![l(vp), l(vl)], &[ValTy::F64])[0];
                    b.store(MemTy::F64, l(fr), slot.offset, l(v));
                }
                patina_ir::frame::Stored::I32 if s.ty == patina_sema::Ty::Bool => {
                    let c0 = b.load(MemTy::U8, l(vp), 0);
                    let t = b.bin32(BinOp::Eq, l(c0), i32c(i32::from(b't')));
                    b.store(MemTy::I32, l(fr), slot.offset, l(t));
                }
                patina_ir::frame::Stored::Bytes => {
                    // A key or a string, written in quotes.
                    let (at, len) = (
                        b.set(ValTy::I32, Expr::Op(l(vp))),
                        b.set(ValTy::I32, Expr::Op(l(vl))),
                    );
                    let c0 = b.load(MemTy::U8, l(vp), 0);
                    let quoted = b.bin32(BinOp::Eq, l(c0), i32c(i32::from(b'"')));
                    b.if_(l(quoted), |b| {
                        b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(1)));
                        b.assign(len, Expr::Bin(BinOp::Sub, ValTy::I32, l(len), i32c(2)));
                    });
                    b.store(MemTy::I32, l(fr), slot.offset, l(at));
                    b.store(MemTy::I32, l(fr), slot.offset + 4, l(len));
                }
                _ => {
                    return Err(format!(
                        "`{}`'s setting `{}` is of a type a block's kind settings don't carry in this compiler",
                        c.name, s.name
                    ));
                }
            }
        }
        b.ret(vec![l(ctx)]);
        Ok(b.finish())
    }
}

/// A setting's default as RON text, as a kind's settings carry it.
pub fn ron_text(c: &patina_sema::items::Const) -> String {
    use patina_sema::items::Const;
    match c {
        Const::Int(n) => n.to_string(),
        Const::Bool(b) => b.to_string(),
        Const::Float(bits) => format!("{:?}", f64::from_bits(*bits)),
        Const::Str(s) | Const::Asset(s) => format!("{s:?}"),
        _ => String::new(),
    }
}
