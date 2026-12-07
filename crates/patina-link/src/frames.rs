//! A run's frames as the core keeps them: fresh zeroed memory of the call's heap. A
//! backend lays its frame table out over these.

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::{BinOp, Function, Inst, ValTy, runtime};

/// `patina.frames.new(size) -> ptr`: `size` bytes of the call's heap, zeroed.
pub const NEW: &str = "patina.frames.new";
/// [`NEW`].
pub fn new_fn() -> Function {
    let mut b = FnBuilder::new(NEW, vec![ValTy::I32], vec![ValTy::I32]);
    let size = b.bin32(BinOp::Add, l(b.param(0)), i32c(7));
    let size = b.bin32(BinOp::And, l(size), i32c(!7));
    let p = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    // One instruction whatever the size: a loop here made every call onto another
    // entity cost in proportion to the number of components in the mod.
    b.emit(Inst::Zero {
        dst: l(p),
        len: l(size),
    });
    b.ret(vec![l(p)]);
    b.finish()
}
