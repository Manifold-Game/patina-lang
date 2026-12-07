//! A failed call undone on a generic host (A2): the frames it changed put back.
//!
//! The lowering saves the run's frames before a call that can fail
//! ([`patina_ir::SAVE_FRAMES`]) and puts them back when it fails
//! ([`patina_ir::RESTORE_FRAMES`]); a host backend provides both, since it knows
//! where the frames are. Here every unit has one frame, listed in the frame table, so
//! a save is a copy of each frame into fresh memory of the heap, and a restore the
//! copy back. What the failed call raised is dropped by the event queue
//! ([`super::events::Events`]), which the nested run's begin and end mark.

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::frame::FrameLayout;
use patina_ir::lower::ctx_offset;
use patina_ir::{BinOp, Function, Inst, MemTy, ValTy, runtime};

/// Each frame's size, rounded up to whole eight-byte words as
/// [`crate::frames::NEW`] made it.
fn sizes(layouts: &[FrameLayout]) -> Vec<i32> {
    layouts.iter().map(|f| ((f.size + 7) & !7) as i32).collect()
}

/// `patina.frames.save(table) -> saved` and `patina.frames.restore(table, saved)`
/// for frames laid out as `layouts`, in the table's order.
pub(super) fn frame_saves(layouts: &[FrameLayout]) -> [Function; 2] {
    let sizes = sizes(layouts);
    let total: i32 = sizes.iter().sum();

    let mut b = FnBuilder::new(patina_ir::SAVE_FRAMES, vec![ValTy::I32], vec![ValTy::I32]);
    let table = b.param(0);
    let buf = b.call_fn(
        runtime::ALLOC,
        vec![i32c(total.max(8)), i32c(8)],
        &[ValTy::I32],
    )[0];
    let mut at = 0;
    for (c, size) in sizes.iter().enumerate() {
        let f = b.load(MemTy::I32, l(table), ctx_offset(c as u16));
        let dst = b.bin32(BinOp::Add, l(buf), i32c(at));
        b.emit(Inst::Copy {
            dst: l(dst),
            src: l(f),
            len: i32c(*size),
        });
        at += size;
    }
    b.ret(vec![l(buf)]);
    let save = b.finish();

    let mut b = FnBuilder::new(
        patina_ir::RESTORE_FRAMES,
        vec![ValTy::I32, ValTy::I32],
        vec![],
    );
    let (table, buf) = (b.param(0), b.param(1));
    let mut at = 0;
    for (c, size) in sizes.iter().enumerate() {
        let f = b.load(MemTy::I32, l(table), ctx_offset(c as u16));
        let src = b.bin32(BinOp::Add, l(buf), i32c(at));
        b.emit(Inst::Copy {
            dst: l(f),
            src: l(src),
            len: i32c(*size),
        });
        at += size;
    }
    let restore = b.finish();
    [save, restore]
}
