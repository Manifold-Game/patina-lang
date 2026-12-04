//! Items and coins a block's cell keeps of a component the block needs [B3]: each
//! of its coins vars, and each entry of a map of items or coins, is a cell in the
//! engine's item cells on the block (`manifold-item:cells`), not in the cell's
//! record. A block's code reaches them with the run's own cell
//! (`amounts.take-from-block`, `put-into-block`, `block-value-of`); in the `on
//! broken` of the block that stood there, they are what it held when it broke,
//! which the engine keeps for that run and drops (stacks on the ground, coins to
//! lost-and-found) once it has run. Nothing is put into what a broken block held.
//!
//! The lowering names a block-held component's cell ops with these functions; each
//! takes the entity form's values and, outside a block's run (the cell global 0)
//! or on an entity (an id that isn't the run's cell's subject), is the entity
//! form.

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::{BinOp, Expr, Function, Local, MemTy, Module, Operand, UnOp, ValTy};

use crate::blocks::{CELL_BROKEN, CELL_SPACE_HIGH, CELL_SPACE_LOW, CELL_X, CELL_Y, CELL_Z};
use crate::glue::Glue;
use crate::glue_ext::{AMOUNT_PUT, AMOUNT_PUT_AT, AMOUNT_TAKE, AMOUNT_VALUE_OF, CallWords, Gives};

/// `take(cell…, count) -> (status, held)` of a block-held component's cell.
pub const BLOCK_TAKE: &str = "patina.amount.block.take";
/// `put(cell…, held)`.
pub const BLOCK_PUT: &str = "patina.amount.block.put";
/// `put(cell…, held)` into a map entry's cell.
pub const BLOCK_PUT_AT: &str = "patina.amount.block.put_at";
/// `value_of(cell…) -> value`.
pub const BLOCK_VALUE_OF: &str = "patina.amount.block.value_of";

/// What a block's cell holds at most, in the engine's words.
const TOO_MANY: &str = "the block holds as many cells as it may: each of its coins vars, and each map entry's item or coins, takes one";
/// A put into what a broken block held.
const NOT_PERMITTED: &str = "what a broken block held is only taken from, in its `on broken`; nothing is put into it, or the mod may not change that amount";

impl Glue<'_> {
    /// The block forms of the cell ops, for a mod whose blocks keep items or coins;
    /// a map entry's put when the mod puts into one (`entries`).
    pub fn block_amount_fns(&self, m: &mut Module, entries: bool) -> Result<Vec<Function>, String> {
        let cell = [ValTy::I64, ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32];
        let words = CallWords {
            too_many_cells: Some(TOO_MANY),
            not_permitted: Some(NOT_PERMITTED),
            ..CallWords::default()
        };
        let mut out = Vec::new();
        // take(cell…, count) -> (status, held)
        let mut params = cell.to_vec();
        params.push(ValTy::I64);
        let mut b = FnBuilder::new(BLOCK_TAKE, params, vec![ValTy::I32, ValTy::I32]);
        let c = self.or_entity(m, &mut b, AMOUNT_TAKE, 6, &[ValTy::I32, ValTy::I32]);
        // None of it: nothing to ask the engine (see [`Glue::amount_fns`]).
        let z = b.un(UnOp::Eqz, ValTy::I64, l(b.param(5)));
        b.if_(l(z), |b| b.ret(vec![i32c(-1), i32c(0)]));
        let mut args = self.block_ref(&mut b, c);
        args.extend([i32c(1), l(b.param(5))]);
        let r = self.amount_call_with(
            m,
            &mut b,
            "take-from-block",
            args,
            Gives::Held,
            true,
            &words,
        )?;
        b.ret(vec![l(r[0]), l(r[1])]);
        out.push(b.finish());
        // put(cell…, held), plain and a map entry's
        for (name, entity) in [(BLOCK_PUT, AMOUNT_PUT), (BLOCK_PUT_AT, AMOUNT_PUT_AT)] {
            if name == BLOCK_PUT_AT && !entries {
                continue;
            }
            let mut params = cell.to_vec();
            params.push(ValTy::I32);
            let mut b = FnBuilder::new(name, params, vec![]);
            let c = self.or_entity(m, &mut b, entity, 6, &[]);
            let z = b.un(UnOp::Eqz, ValTy::I32, l(b.param(5)));
            b.if_(l(z), |b| b.ret(vec![]));
            let mut args = vec![l(b.param(5))];
            args.extend(self.block_ref(&mut b, c));
            self.amount_call_with(
                m,
                &mut b,
                "put-into-block",
                args,
                Gives::Nothing,
                false,
                &words,
            )?;
            b.ret(vec![]);
            out.push(b.finish());
        }
        // value_of(cell…) -> value
        let mut b = FnBuilder::new(BLOCK_VALUE_OF, cell.to_vec(), vec![ValTy::I64]);
        let c = self.or_entity(m, &mut b, AMOUNT_VALUE_OF, 5, &[ValTy::I64]);
        let args = self.block_ref(&mut b, c);
        let r = self.amount_call_with(
            m,
            &mut b,
            "block-value-of",
            args,
            Gives::Value,
            false,
            &words,
        )?;
        b.ret(vec![l(r[0])]);
        out.push(b.finish());
        Ok(out)
    }

    /// The run's cell record, after the entity form for a call outside a block's
    /// run or on an entity: `entity`, called with the function's `n` values, gives
    /// back what it gives.
    fn or_entity(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        entity: &str,
        n: u32,
        gives: &[ValTy],
    ) -> Local {
        let c = b.set(ValTy::I32, Expr::Op(Operand::Global(self.cell_global(m))));
        // The run's cell is the one named when the id is its subject, the id a
        // block's run has for itself.
        let at_cell = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.if_(l(c), |b| {
            let hi = b.load(MemTy::I64, l(c), CELL_SPACE_HIGH);
            let lo = b.load(MemTy::I64, l(c), CELL_SPACE_LOW);
            let [x, y, z] = [CELL_X, CELL_Y, CELL_Z].map(|at| b.load(MemTy::I32, l(c), at));
            let subject = crate::blocks::cell_subject(b, [hi, lo, x, y, z]);
            let same = b.bin64(BinOp::Eq, l(b.param(0)), l(subject));
            b.assign(at_cell, Expr::Op(l(same)));
        });
        let elsewhere = b.un(UnOp::Eqz, ValTy::I32, l(at_cell));
        let args: Vec<Operand> = (0..n).map(|i| l(b.param(i as usize))).collect();
        b.if_(l(elsewhere), |b| {
            let r = b.call_fn(entity, args, gives);
            b.ret(r.into_iter().map(l).collect());
        });
        c
    }

    /// `block-cell-ref`'s flat values for the run's cell `c`, the component's key
    /// and the path the function was given (its values 1 to 4): the cell's world
    /// and place, and whether the run is the `on broken` of the block that stood
    /// there.
    fn block_ref(&self, b: &mut FnBuilder, c: Local) -> Vec<Operand> {
        let mut args = vec![
            l(b.load(MemTy::I64, l(c), CELL_SPACE_HIGH)),
            l(b.load(MemTy::I64, l(c), CELL_SPACE_LOW)),
        ];
        for at in [CELL_X, CELL_Y, CELL_Z] {
            args.push(l(b.load(MemTy::I32, l(c), at)));
        }
        args.extend((1..5).map(|i| l(b.param(i))));
        args.push(l(b.load(MemTy::I32, l(c), CELL_BROKEN)));
        args
    }
}
