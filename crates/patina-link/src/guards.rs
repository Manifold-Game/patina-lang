//! The guards of calls onto another entity (`patina_ir::remote_guard`,
//! `patina_ir::trait_guard`): whether the run's frames go to the host around a call,
//! as the callee's reach says.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Expr, Function, MemTy, ValTy};

/// A remote entry's guard (`patina_ir::remote_guard`): `(own handle, target's
/// handle) -> bool`. A callee that `stays` on its own entity needs the caller's
/// frames in the host only when it is called on the caller's own entity.
pub fn remote_guard_fn(name: &str, stays: bool) -> Function {
    let mut b = FnBuilder::new(name, vec![ValTy::I64, ValTy::I64], vec![ValTy::I32]);
    let needed = if stays {
        b.bin64(BinOp::Eq, l(b.param(0)), l(b.param(1)))
    } else {
        b.set(ValTy::I32, Expr::Op(i32c(1)))
    };
    b.ret(vec![l(needed)]);
    b.finish()
}

/// A remote entry's guard that never asks for the caller's frames: a dependency's
/// function, when nothing of the caller's mod can be reached back (it offers no
/// trait, the one way another mod's code comes back to its units, X3), or a call
/// the host refuses to come back from.
pub fn remote_guard_never_fn(name: &str) -> Function {
    let mut b = FnBuilder::new(name, vec![ValTy::I64, ValTy::I64], vec![ValTy::I32]);
    b.ret(vec![i32c(0)]);
    b.finish()
}

/// [`remote_guard_never_fn`] for a callee whose guard is also given the caller's
/// frame table first (`patina_ir::Names::framed_guards`).
pub fn remote_guard_never_framed_fn(name: &str) -> Function {
    let params = vec![ValTy::I32, ValTy::I64, ValTy::I64];
    let mut b = FnBuilder::new(name, params, vec![ValTy::I32]);
    b.ret(vec![i32c(0)]);
    b.finish()
}

/// The guard of a callee whose code reaches other entities but can touch only
/// `elsewhere` of the mod's units (`patina_sema::access::Access::
/// guard_reads_frames`): `(frame table, own handle, target's handle) -> bool`. The
/// caller's frames go to the host around the call when it is called on the
/// caller's own entity, or when the caller holds a frame of one of those.
pub fn remote_guard_framed_fn(name: &str, elsewhere: &[u16]) -> Function {
    let mut b = FnBuilder::new(
        name,
        vec![ValTy::I32, ValTy::I64, ValTy::I64],
        vec![ValTy::I32],
    );
    let (ctx, own, target) = (b.param(0), b.param(1), b.param(2));
    for &c in elsewhere {
        let frame = b.load(MemTy::I32, l(ctx), patina_ir::lower::ctx_offset(c));
        b.if_(l(frame), |b| b.ret(vec![i32c(1)]));
    }
    let same = b.bin64(BinOp::Eq, l(own), l(target));
    b.ret(vec![l(same)]);
    b.finish()
}

/// A trait function's guard (`patina_ir::trait_guard`): `(own handle, thing's
/// handle, thing's unit) -> bool`. `stays` are the mod's own offering
/// units whose function stays on its entity; a thing of any other unit
/// (another mod's among them) may come back to the caller.
pub fn trait_guard_fn(name: &str, stays: &[u64]) -> Function {
    let mut b = FnBuilder::new(
        name,
        vec![ValTy::I64, ValTy::I64, ValTy::I64],
        vec![ValTy::I32],
    );
    let (own, handle, whose) = (b.param(0), b.param(1), b.param(2));
    for id in stays {
        let is = b.bin64(BinOp::Eq, l(whose), i64c(*id as i64));
        b.if_(l(is), |b| {
            let same = b.bin64(BinOp::Eq, l(own), l(handle));
            b.ret(vec![l(same)]);
        });
    }
    b.ret(vec![i32c(1)]);
    b.finish()
}
