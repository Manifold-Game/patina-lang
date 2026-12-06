//! A block's container [B3; the owner's decision, 2026-12-04]: the one its cell
//! holds, which a block's code names by needing an `Inventory`
//! (`needs storage: Inventory`), its layout the definition's
//! (`manifold:container_layout`).
//!
//! The block's `Inventory` value is no entity: the handle 0 and the id the run's
//! cell has for itself (its subject, [`crate::blocks::cell_subject`]), as a
//! block-held component's cells are named ([`crate::block_cells`]). When a mod's
//! code names one, an inventory's functions (`take`, `give`, `has`, `count`,
//! `has_room_for`) begin by asking whether they were given it, and then are the
//! block's: the engine's `amounts` functions on a block's container
//! (`lift-from-block`, `place-into-block`, `block-count`, `block-room-for`). In
//! the `on broken` of the block that stood there they read and take what the
//! container held when the block broke, which the engine keeps for that run and
//! spills at the block once it has run; nothing is given to it.
//! `drop_all()` lays every stack on the ground at the block
//! (`drop-all-from-block`).

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy};

use crate::blocks::{CELL_BROKEN, CELL_SPACE_HIGH, CELL_SPACE_LOW, CELL_X, CELL_Y, CELL_Z};
use crate::glue::Glue;
use crate::glue_ext::{CallWords, FAIL_HERE, Gives};

/// `() -> (handle, id)`: the block's own container, `(0, 0)` outside a block's run.
pub const BLOCK_INVENTORY: &str = "patina.host.block.inventory";
/// `drop_all(handle, id)`.
pub const INVENTORY_DROP_ALL: &str = "patina.host.inventory.drop_all";
/// The block forms of [`crate::items::ITEM_TAKE`], `ITEM_ROOM`, `ITEM_GIVE` and
/// the inventory's `has` and `count`, each with its entity form's values.
pub const BLOCK_TAKE: &str = "patina.host.block.inventory.take";
pub const BLOCK_ROOM: &str = "patina.host.block.inventory.room";
pub const BLOCK_GIVE: &str = "patina.host.block.inventory.give";
pub const BLOCK_HAS: &str = "patina.host.block.inventory.has";
pub const BLOCK_COUNT: &str = "patina.host.block.inventory.count";

/// The words of a call on what a broken block held, or a container the mod may
/// not change.
const NOT_PERMITTED: &str = "what a broken block's container held is only taken from, in its `on broken`, by the mod that declares the block; nothing is given to it";

impl Glue<'_> {
    /// The run's cell's subject, the id a block's run has for itself; 0 outside
    /// one.
    fn own_subject(&self, m: &mut Module, b: &mut FnBuilder) -> Local {
        let c = b.set(ValTy::I32, Expr::Op(Operand::Global(self.cell_global(m))));
        let id = b.set(ValTy::I64, Expr::Op(i64c(0)));
        b.if_(l(c), |b| {
            let hi = b.load(MemTy::I64, l(c), CELL_SPACE_HIGH);
            let lo = b.load(MemTy::I64, l(c), CELL_SPACE_LOW);
            let [x, y, z] = [CELL_X, CELL_Y, CELL_Z].map(|at| b.load(MemTy::I32, l(c), at));
            let subject = crate::blocks::cell_subject(b, [hi, lo, x, y, z]);
            b.assign(id, Expr::Op(l(subject)));
        });
        id
    }

    /// A block's container is the engine's to hold (`block_containers`, B3): a
    /// mod that names one isn't built against an engine without it, and says so
    /// [the owner's decision, 2026-12-05].
    fn block_containers(&self) -> Result<(), String> {
        if self.bundle.description.features.get("block_containers") == Some(&true) {
            return Ok(());
        }
        Err("this engine holds no container for a block (`block_containers`, B3): a block's `Inventory` (`needs storage: Inventory`) and `drop_all()` aren't built against it".into())
    }

    /// [`BLOCK_INVENTORY`].
    pub fn block_inventory_fn(&self, m: &mut Module) -> Result<Function, String> {
        self.block_containers()?;
        let mut b = FnBuilder::new(BLOCK_INVENTORY, vec![], vec![ValTy::I64, ValTy::I64]);
        let id = self.own_subject(m, &mut b);
        b.ret(vec![i64c(0), l(id)]);
        Ok(b.finish())
    }

    /// Whether the inventory `(handle, id)` (the function's values 0 and 1) is the
    /// run's block's own container.
    fn is_own_block(&self, m: &mut Module, b: &mut FnBuilder) -> Local {
        let subject = self.own_subject(m, b);
        let set = b.bin64(BinOp::Ne, l(subject), i64c(0));
        let same = b.bin64(BinOp::Eq, l(b.param(1)), l(subject));
        let no_handle = b.un(UnOp::Eqz, ValTy::I64, l(b.param(0)));
        let both = b.bin32(BinOp::And, l(set), l(same));
        b.bin32(BinOp::And, l(both), l(no_handle))
    }

    /// An inventory function's start, when the mod's code names a block's
    /// container: given that container, it is `block`, called with the
    /// function's `n` values, and gives back what that gives.
    pub(crate) fn or_block(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        block: &str,
        n: u32,
        gives: &[ValTy],
    ) {
        if !self.block_inventory.get() {
            return;
        }
        let own = self.is_own_block(m, b);
        let args: Vec<Operand> = (0..n).map(|i| l(b.param(i as usize))).collect();
        b.if_(l(own), |b| {
            let r = b.call_fn(block, args, gives);
            b.ret(r.into_iter().map(l).collect());
        });
    }

    /// `block-container-ref`'s flat values for the run's cell: its world, its
    /// place, and whether the run is the `on broken` of the block that stood
    /// there.
    fn container_ref(&self, m: &mut Module, b: &mut FnBuilder) -> Vec<Operand> {
        let c = b.set(ValTy::I32, Expr::Op(Operand::Global(self.cell_global(m))));
        let mut args = vec![
            l(b.load(MemTy::I64, l(c), CELL_SPACE_HIGH)),
            l(b.load(MemTy::I64, l(c), CELL_SPACE_LOW)),
        ];
        for at in [CELL_X, CELL_Y, CELL_Z] {
            args.push(l(b.load(MemTy::I32, l(c), at)));
        }
        args.push(l(b.load(MemTy::I32, l(c), CELL_BROKEN)));
        args
    }

    fn block_words() -> CallWords {
        CallWords {
            not_permitted: Some(NOT_PERMITTED),
            ..CallWords::default()
        }
    }

    /// The block forms of the inventory's functions the mod calls: `take`
    /// ([`BLOCK_TAKE`]), `has_room_for`, `give`, `has` and `count`; none when its
    /// code names no block's container.
    pub fn block_inventory_fns(
        &self,
        m: &mut Module,
        take: bool,
        room: bool,
        give: bool,
        has: bool,
        count: bool,
    ) -> Result<Vec<Function>, String> {
        let mut out = Vec::new();
        if !self.block_inventory.get() {
            return Ok(out);
        }
        self.block_containers()?;
        if take {
            out.push(self.block_take(m)?);
        }
        if room {
            let mut b = FnBuilder::new(
                BLOCK_ROOM,
                vec![
                    ValTy::I64,
                    ValTy::I64,
                    ValTy::I32,
                    ValTy::I32,
                    ValTy::I32,
                    ValTy::I64,
                ],
                vec![ValTy::I32],
            );
            let n = b.un(UnOp::Wrap, ValTy::I64, l(b.param(5)));
            let mut args = self.container_ref(m, &mut b);
            args.extend([l(b.param(3)), l(b.param(4)), l(n)]);
            let r = self.amount_call_with(
                m,
                &mut b,
                "block-room-for",
                args,
                Gives::Held,
                false,
                &Self::block_words(),
            )?;
            let all = b.bin32(BinOp::Eq, l(r[0]), l(n));
            b.ret(vec![l(all)]);
            out.push(b.finish());
        }
        if give {
            let mut b = FnBuilder::new(
                BLOCK_GIVE,
                vec![
                    ValTy::I64,
                    ValTy::I64,
                    ValTy::I32,
                    ValTy::I32,
                    ValTy::I32,
                    ValTy::I64,
                ],
                vec![ValTy::I32],
            );
            let mut args = vec![l(b.param(2))];
            args.extend(self.container_ref(m, &mut b));
            // No room for it is a status of 0 (`BagFull.full`), the stack still the
            // run's, as an entity's give.
            let words = CallWords {
                no_room: true,
                not_permitted: Some(NOT_PERMITTED),
                ..CallWords::default()
            };
            let st = self.amount_call_with(
                m,
                &mut b,
                "place-into-block",
                args,
                Gives::Nothing,
                false,
                &words,
            )?;
            b.ret(vec![l(st[0])]);
            out.push(b.finish());
        }
        for (wanted, name, sum) in [(has, BLOCK_HAS, false), (count, BLOCK_COUNT, true)] {
            if !wanted {
                continue;
            }
            let mut b = FnBuilder::new(
                name,
                vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
                vec![if sum { ValTy::I64 } else { ValTy::I32 }],
            );
            let mut args = self.container_ref(m, &mut b);
            args.extend([l(b.param(2)), l(b.param(3))]);
            let r = self.amount_call_with(
                m,
                &mut b,
                "block-count",
                args,
                Gives::Value,
                false,
                &Self::block_words(),
            )?;
            if sum {
                b.ret(vec![l(r[0])]);
            } else {
                let some = b.bin64(BinOp::Ne, l(r[0]), i64c(0));
                b.ret(vec![l(some)]);
            }
            out.push(b.finish());
        }
        Ok(out)
    }

    /// [`BLOCK_TAKE`]: all of a slot's stack, as [`crate::items::ITEM_TAKE`]
    /// gives it; none for an empty slot, or one past the last.
    fn block_take(&self, m: &mut Module) -> Result<Function, String> {
        let amounts = self.amounts_if();
        let (kind_of, kind_sig) = self.import(m, &amounts, "held-kind")?;
        let kind_ret = self.types.result_of(&amounts, "held-kind")?;
        let (kind_po, _, _) = self.types.result_payload(&kind_ret)?;
        let spent = Self::text(m, "the items were already handed on");
        let mut b = FnBuilder::new(
            BLOCK_TAKE,
            vec![ValTy::I64, ValTy::I64, ValTy::I64],
            vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64],
        );
        let slot = b.param(2);
        let none = vec![i32c(0), i32c(0), i32c(0), i32c(0), i64c(0)];
        let negative = b.bin64(BinOp::LtS, l(slot), i64c(0));
        let huge = b.bin64(BinOp::GtS, l(slot), i64c(i64::from(u32::MAX)));
        let out_of = b.bin32(BinOp::Or, l(negative), l(huge));
        b.if_(l(out_of), |b| b.ret(none.clone()));
        let at = b.un(UnOp::Wrap, ValTy::I64, l(slot));
        let mut args = self.container_ref(m, &mut b);
        // All of it: `count` none.
        args.extend([l(at), i32c(0), i32c(0)]);
        let r = self.amount_call_with(
            m,
            &mut b,
            "lift-from-block",
            args,
            Gives::Held,
            true,
            &Self::block_words(),
        )?;
        let (status, held) = (r[0], r[1]);
        let empty = b.bin32(BinOp::Ne, l(status), i32c(-1));
        b.if_(l(empty), |b| b.ret(none.clone()));
        let kp = Self::alloc(&mut b, self.types.size(&kind_ret).max(16), 8);
        let args = vec![l(held), l(kp)];
        self.checked_read(&kind_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: kind_of,
            args,
            results: vec![],
        });
        let bad = b.load(MemTy::U8, l(kp), 0);
        b.if_(l(bad), |b| {
            b.call_fn(FAIL_HERE, vec![spent.0.clone(), spent.1.clone()], &[]);
        });
        let kind = b.load(MemTy::I32, l(kp), kind_po);
        let kind_len = b.load(MemTy::I32, l(kp), kind_po + 4);
        let n = self.amount_call(m, &mut b, "held-value", vec![l(held)], Gives::Value, false)?[0];
        b.ret(vec![i32c(1), l(held), l(kind), l(kind_len), l(n)]);
        Ok(b.finish())
    }

    /// [`INVENTORY_DROP_ALL`]: the block's container's stacks on the ground at
    /// it; an entity's inventory fails the run.
    pub fn inventory_drop_all_fn(&self, m: &mut Module) -> Result<Function, String> {
        self.block_containers()?;
        let entity = Self::text(
            m,
            "`drop_all()` drops a block's own container: an entity's inventory isn't dropped",
        );
        let mut b = FnBuilder::new(INVENTORY_DROP_ALL, vec![ValTy::I64, ValTy::I64], vec![]);
        let own = self.is_own_block(m, &mut b);
        let elsewhere = b.un(UnOp::Eqz, ValTy::I32, l(own));
        b.if_(l(elsewhere), |b| {
            b.call_fn(FAIL_HERE, vec![entity.0.clone(), entity.1.clone()], &[]);
            b.ret(vec![]);
        });
        let args = self.container_ref(m, &mut b);
        self.amount_call_with(
            m,
            &mut b,
            "drop-all-from-block",
            args,
            Gives::Held,
            false,
            &Self::block_words(),
        )?;
        b.ret(vec![]);
        Ok(b.finish())
    }
}
