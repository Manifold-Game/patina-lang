//! A zone's area [B6; the owner's decision, 2026-12-04]: `zone.area`, the block cells
//! the entity's trigger volume holds where it stands now, as an `Area?` box, through
//! the engine's `entity.zone-of`.
//!
//! A zone is a placed thing whose archetype's data file declares a trigger volume
//! (`"manifold-ai:trigger-volume": (size: (6, 6, 6))`), the volume the engine watches
//! for `zone_entered` and `zone_left`. The engine says which cells it holds (the cells
//! whose centre is inside the box, its low ends in and its high ends out), so code
//! protects or fills the same cells that entering is heard in. An entity with no
//! trigger volume, one of no size, or one that is gone has none.

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::{Function, Inst, MemTy, Module, Operand, UnOp, ValTy};

use crate::glue::Glue;

/// `(handle, id) -> Area?`: the entity's zone's cells, a box, or none.
pub const ZONE_AREA: &str = "patina.host.entity.zone_area";

/// A zero of a flat value's type.
fn zero(t: ValTy) -> Operand {
    match t {
        ValTy::I32 => Operand::I32(0),
        ValTy::I64 => Operand::I64(0),
        ValTy::F64 => Operand::F64(0),
        ValTy::F32 => Operand::F32(0),
    }
}

impl Glue<'_> {
    /// [`ZONE_AREA`] over the host's `zone-of` (`read`).
    pub fn zone_area_fn(
        &self,
        m: &mut Module,
        read: &(String, String),
    ) -> Result<Function, String> {
        let (callee, sig) = self.import(m, &read.0, &read.1)?;
        let ret = self.types.result_of(&read.0, &read.1)?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let (some_po, _) = self
            .types
            .option_payload(&ok.ok_or("`entity.zone-of` gives nothing")?)?;
        let area = self.area.clone();
        if area.len() < crate::shapes::AREA_VALUES {
            return Err("`Area` is not the prelude's of three shapes".into());
        }
        // An `Area?`: whether it is there, then the area's values (its case, a box's
        // corners, the other shapes' values).
        let mut results = vec![ValTy::I32];
        results.extend(area.iter().copied());
        let mut b = FnBuilder::new(ZONE_AREA, vec![ValTy::I64, ValTy::I64], results.clone());
        let handle = b.param(0);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(handle), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the zone's area was not read")?;
        let some = b.load(MemTy::U8, l(rp), po);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
        let nothing: Vec<Operand> = results.iter().map(|t| zero(*t)).collect();
        b.if_(l(none), |b| b.ret(nothing.clone()));
        // A box (case 0) from its smaller corner to its larger: a `block-box`'s two
        // places, three `s32`s each.
        let at = po + some_po;
        let mut out = vec![i32c(1), i32c(0)];
        for k in 0..6u32 {
            let v = b.load(MemTy::I32, l(rp), at + 4 * k);
            let wide = b.un(UnOp::ExtendS, ValTy::I32, l(v));
            out.push(l(wide));
        }
        out.extend(results[out.len()..].iter().map(|t| zero(*t)));
        b.ret(out);
        Ok(b.finish())
    }
}
