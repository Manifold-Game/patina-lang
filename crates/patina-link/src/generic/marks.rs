//! Where a growing list of the run's stood at each open nested run: what a part of
//! the module that keeps one (the event queue, [`super::events`]; the task table,
//! [`super::paused`]) records at a nested run's begin ([`Inst::RunBegin`]), so that
//! when the run fails ([`Inst::RunEnd`] given 0) what it added is dropped. A call
//! that can fail is a transaction inside the run's: what it raised and the tasks it
//! started go with it (`docs/decisions.md`, Failure).
//!
//! The marks are a stack in the run's heap, four bytes apiece (the list's length at
//! each open begin), made room for as runs nest.

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::{BinOp, Function, GlobalId, Inst, Local, MemTy, Module, Operand, ValTy, runtime};

/// A stack of marks over one list's length: where it is, how many bytes it takes,
/// and room for how many.
pub(super) struct Marks {
    at: GlobalId,
    depth: GlobalId,
    room: GlobalId,
}

impl Marks {
    /// A new, empty stack, its globals added to `m`.
    pub(super) fn new(m: &mut Module) -> Marks {
        Marks {
            at: m.global(0),
            depth: m.global(0),
            room: m.global(0),
        }
    }

    /// At a run's start: no marks, with no memory yet.
    pub(super) fn clear(&self, b: &mut FnBuilder) {
        for g in [self.at, self.depth, self.room] {
            b.emit(Inst::SetGlobal(g, i32c(0)));
        }
    }

    /// `name()`: a nested run begins, the list's length `len` kept.
    pub(super) fn begin_fn(&self, name: &str, len: GlobalId) -> Function {
        let mut b = FnBuilder::new(name, vec![], vec![]);
        let need = b.bin32(BinOp::Add, Operand::Global(self.depth), i32c(4));
        let full = b.bin32(BinOp::GtS, l(need), Operand::Global(self.room));
        b.if_(l(full), |b| {
            let twice = b.bin32(BinOp::Mul, Operand::Global(self.room), i32c(2));
            let room = b.bin32(BinOp::Add, l(twice), i32c(64));
            let p = b.call_fn(runtime::ALLOC, vec![l(room), i32c(4)], &[ValTy::I32])[0];
            b.emit(Inst::Copy {
                dst: l(p),
                src: Operand::Global(self.at),
                len: Operand::Global(self.depth),
            });
            b.emit(Inst::SetGlobal(self.at, l(p)));
            b.emit(Inst::SetGlobal(self.room, l(room)));
        });
        let at = b.bin32(
            BinOp::Add,
            Operand::Global(self.at),
            Operand::Global(self.depth),
        );
        b.store(MemTy::I32, l(at), 0, Operand::Global(len));
        b.emit(Inst::SetGlobal(self.depth, l(need)));
        b.ret(vec![]);
        b.finish()
    }

    /// How deep the runs are nested, as a number that grows with each begin.
    pub(super) fn depth(&self) -> Operand {
        Operand::Global(self.depth)
    }

    /// `name(ok)`: the innermost nested run ends. `ended` is given `ok`, the depth
    /// ([`Marks::depth`]) already the one around it. When it failed, `undo` is given
    /// the length its begin kept (what it added is past it), then the list `len` is
    /// cut back to it.
    pub(super) fn end_fn(
        &self,
        name: &str,
        len: GlobalId,
        ended: impl FnOnce(&mut FnBuilder, Local),
        undo: impl FnOnce(&mut FnBuilder, Local),
    ) -> Function {
        let mut b = FnBuilder::new(name, vec![ValTy::I32], vec![]);
        let ok = b.param(0);
        let depth = b.bin32(BinOp::Sub, Operand::Global(self.depth), i32c(4));
        b.emit(Inst::SetGlobal(self.depth, l(depth)));
        ended(&mut b, ok);
        let failed = b.bin32(BinOp::Eq, l(ok), i32c(0));
        b.if_(l(failed), |b| {
            let at = b.bin32(BinOp::Add, Operand::Global(self.at), l(depth));
            let mark = b.load(MemTy::I32, l(at), 0);
            undo(b, mark);
            b.emit(Inst::SetGlobal(len, l(mark)));
        });
        b.ret(vec![]);
        b.finish()
    }
}
