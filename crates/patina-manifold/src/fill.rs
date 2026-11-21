//! `wait world.fill(area, with: @kind)` on the engine's fills (blocks-1 E1, host
//! feature `world_fill`) [B6; world-fill]:
//!
//! - [`FILL`]: the area's corners and the block's value, `world-edit.fill` as the
//!   run's edits act (the player who caused the run, else the mod), in the run's
//!   world. The job, or the refusal in words: the wait's `FillError.refused`.
//! - [`FILL_DONE`]: the `FillDone` a fill's end wakes its task with: the count
//!   changed, `refused(words)` or `conflict`.
//!
//! The task pauses on `(job, event_key("World.fill_done"))` through the event waits
//! of lang-core-3 I4c ([`crate::event_waits`]), the job as the lasting id.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::{FILL, FILL_DONE};
use patina_ir::{BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy};

use crate::codec::{read_varint, read_varint32};
use crate::glue::{Glue, fill};
use crate::glue_ext::FAIL_HERE;

/// The `FillError` cases, as the prelude numbers them.
const REFUSED: i32 = 0;
const CONFLICT: i32 = 1;

/// `FillOutcome`'s variants, as the engine numbers them.
const COMMITTED: i32 = 0;
const OUTCOME_REFUSED: i32 = 1;

impl Glue<'_> {
    /// [`FILL`]`(area…, key, len) -> (status, job, words, len)`. `area` is the
    /// prelude's `Area`'s flat values: its case, then each case's values (a box's
    /// two corners, three whole numbers each). A shape the engine can't fill, and a
    /// refusal, give `refused` and the words.
    pub fn fill_fn(&self, m: &mut Module, area: &[ValTy]) -> Result<Function, String> {
        let edit = self.edit_if();
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (asset_id, id_sig) = self.import(m, &entity_if, "asset-id")?;
        let id_ret = self.types.result_of(&entity_if, "asset-id")?;
        let (id_po, id_ok, _) = self.types.result_payload(&id_ret)?;
        let (some_po, _) = self
            .types
            .option_payload(&id_ok.ok_or("`entity.asset-id` gives nothing")?)?;
        let (fill_call, sig) = self.import(m, &edit, "fill")?;
        let ret = self.types.result_of(&edit, "fill")?;
        let (po, _, err) = self.types.result_payload(&ret)?;
        let err = err.ok_or("`world-edit.fill` gives no error")?;
        let words_at = po + self.types.variant_payload(&err)?;
        let cases = self.types.cases(&err)?;
        let actor = self.types.param_of(&edit, "fill", "actor")?;
        let mod_self = self.types.case(&actor, "mod-self")?;
        let player_case = self.types.case(&actor, "player")?;
        let actor_flat = self.types.flat(&actor)?;
        let (reg, reg_len) = Self::text(m, "manifold:block");
        let (lacks, lacks_len) = Self::text(m, "the game has no block of the type `fill` names");
        let (shape, shape_len) = Self::text(m, "this engine fills only boxes");
        if area.len() < 7 {
            return Err("`Area` is not a box of two corners".into());
        }
        let mut params = area.to_vec();
        params.extend([ValTy::I32, ValTy::I32]);
        let mut b = FnBuilder::new(
            FILL,
            params,
            vec![ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
        );
        let case = b.param(0);
        let corners: Vec<Local> = (1..7).map(|k| b.param(k)).collect();
        let (key, key_len) = (b.param(area.len()), b.param(area.len() + 1));
        // A shape other than a box: none the engine fills yet.
        b.if_(l(case), |b| {
            b.ret(vec![
                i32c(REFUSED),
                i64c(0),
                shape.clone(),
                shape_len.clone(),
            ]);
        });
        // The block's value: its type's default, as `set_block` names one.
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
            "the type `fill` names was not looked up",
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
        let [who, peer, ph, pl] = self.run_actor(m, &mut b, mod_self, player_case);
        let mut args = fill(vec![l(who), l(peer), l(ph), l(pl)], &actor_flat);
        args.extend([l(hi), l(lo)]);
        for v in &corners {
            args.push(l(b.un(UnOp::Wrap, ValTy::I64, l(*v))));
        }
        args.push(l(value));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        args.push(l(rp));
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: fill_call,
            args,
            results: vec![],
        });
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
                        // `protected` says the protection's own words; the others
                        // say what they are, then the engine's code or node.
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
        Ok(b.finish())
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
