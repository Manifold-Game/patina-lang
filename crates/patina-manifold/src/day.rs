//! The world's day [TIER-2 A5]: `world.clock.day` and `world.clock.day_length` over
//! the engine's `world-time.day-of`, and `world.clock.set(.noon)` over
//! `world-clock.set-time-of-day`. Server code's, as the rest of the clock is.
//!
//! In a world with no day, `day` is 0 and `day_length` is 0s (as `now` is noon
//! there). `set` needs the `world.set-time` permission (the build asks for it of
//! mod.toml); a refusal fails the run.

use patina_ir::build::{FnBuilder, i64c, l};
use patina_ir::{BinOp, Expr, Function, Inst, MemTy, Module, Operand, UnOp, ValTy};

use crate::glue::Glue;

/// `world.clock.day`: `() -> int`.
pub const CLOCK_DAY: &str = "patina.clock.day";
/// `world.clock.day_length`: `() -> time` (seconds).
pub const CLOCK_DAY_LENGTH: &str = "patina.clock.day_length";
/// `world.clock.set(to)`: `(seconds from midnight) -> ()`.
pub const CLOCK_SET: &str = "patina.clock.set";

impl Glue<'_> {
    /// [`CLOCK_DAY`] (`length` false) or [`CLOCK_DAY_LENGTH`] (true): `day-of` the
    /// run's world, its count or its length; 0 with no day.
    pub(crate) fn day_fn(&self, m: &mut Module, length: bool) -> Result<Function, String> {
        let iface = format!("manifold:world/world-time@{}", self.resolved.version);
        let (day_of, sig) = self.import(m, &iface, "day-of")?;
        let ret = self.types.result_of(&iface, "day-of")?;
        let (dpo, day) = self.types.option_payload(&ret)?;
        let (name, out) = if length {
            (CLOCK_DAY_LENGTH, ValTy::F64)
        } else {
            (CLOCK_DAY, ValTy::I64)
        };
        let mut b = FnBuilder::new(name, vec![], vec![out]);
        let (hi, lo) = self.run_space(m, &mut b);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(hi), l(lo), l(rp)];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: day_of,
            args,
            results: vec![],
        });
        let some = b.load(MemTy::U8, l(rp), 0);
        let answer = if length {
            let (at, _) = self.types.field(&day, "length-secs")?;
            let v = b.set(ValTy::F64, Expr::Op(Operand::F64(0f64.to_bits())));
            b.if_(l(some), |b| {
                let bits = b.load(MemTy::I32, l(rp), dpo + at);
                b.assign(v, Expr::Un(UnOp::F32BitsToF64, ValTy::I32, l(bits)));
            });
            v
        } else {
            let (at, _) = self.types.field(&day, "count")?;
            let v = b.set(ValTy::I64, Expr::Op(i64c(0)));
            b.if_(l(some), |b| {
                let n = b.load(MemTy::I64, l(rp), dpo + at);
                // Past an `int`'s range is no day a world reaches.
                let neg = b.bin64(BinOp::LtS, l(n), i64c(0));
                b.if_(l(neg), |b| b.assign(n, Expr::Op(i64c(i64::MAX))));
                b.assign(v, Expr::Op(l(n)));
            });
            v
        };
        b.ret(vec![l(answer)]);
        Ok(b.finish())
    }

    /// [`CLOCK_SET`]: the time of day as the fraction of a day the engine takes,
    /// `set-time-of-day` of the run's world. The day count stays.
    pub(crate) fn clock_set_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:world/world-clock@{}", self.resolved.version);
        let (set, sig) = self.import(m, &iface, "set-time-of-day")?;
        let ret = self.types.result_of(&iface, "set-time-of-day")?;
        let mut b = FnBuilder::new(CLOCK_SET, vec![ValTy::I64], vec![]);
        let secs = b.param(0);
        let f = b.set(ValTy::F64, Expr::Un(UnOp::I64ToF64, ValTy::I64, l(secs)));
        let x = b.set(
            ValTy::F64,
            Expr::Bin(
                BinOp::DivS,
                ValTy::F64,
                l(f),
                Operand::F64(86_400f64.to_bits()),
            ),
        );
        let fraction = b.set(ValTy::F32, Expr::Un(UnOp::F64ToF32, ValTy::F64, l(x)));
        let (hi, lo) = self.run_space(m, &mut b);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(hi), l(lo), l(fraction), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: set,
            args,
            results: vec![],
        });
        self.refuse_saying(
            &mut b,
            m,
            &ret,
            rp,
            "the time of day was not set",
            &[],
            &[
                ("not-permitted", "the mod lacks `world.set-time`"),
                ("unknown-space", "the world is not open"),
            ],
        )?;
        b.ret(vec![]);
        Ok(b.finish())
    }
}
