//! A builder for writing PIR by hand: the runtime library and a host backend's glue
//! are PIR built in Rust (docs/compiler-architecture.md, "Memory and the runtime
//! library"), and this keeps that code close to what it means.

use crate::{BinOp, Callee, Expr, Function, Inst, Local, MemTy, Operand, UnOp, ValTy};

pub struct FnBuilder {
    pub f: Function,
    out: Vec<Vec<Inst>>,
}

/// Shorthands for operands.
pub fn l(x: Local) -> Operand {
    Operand::Local(x)
}
pub fn i32c(n: i32) -> Operand {
    Operand::I32(n)
}
pub fn i64c(n: i64) -> Operand {
    Operand::I64(n)
}

impl FnBuilder {
    pub fn new(name: impl Into<String>, params: Vec<ValTy>, results: Vec<ValTy>) -> Self {
        FnBuilder {
            f: Function::new(name, params, results),
            out: vec![Vec::new()],
        }
    }

    pub fn param(&self, i: usize) -> Local {
        self.f.param(i)
    }

    pub fn finish(mut self) -> Function {
        self.f.body = self.out.pop().expect("the body");
        assert!(self.out.is_empty(), "an unclosed block in {}", self.f.name);
        self.f
    }

    pub fn emit(&mut self, i: Inst) {
        self.out.last_mut().expect("an open list").push(i);
    }

    pub fn local(&mut self, ty: ValTy) -> Local {
        self.f.local(ty)
    }

    /// A new local holding `e`.
    pub fn set(&mut self, ty: ValTy, e: Expr) -> Local {
        let t = self.f.local(ty);
        self.emit(Inst::Set(t, e));
        t
    }

    pub fn assign(&mut self, to: Local, e: Expr) {
        self.emit(Inst::Set(to, e));
    }

    pub fn bin32(&mut self, op: BinOp, a: Operand, b: Operand) -> Local {
        self.set(ValTy::I32, Expr::Bin(op, ValTy::I32, a, b))
    }

    pub fn bin64(&mut self, op: BinOp, a: Operand, b: Operand) -> Local {
        let ty = match op {
            BinOp::Eq
            | BinOp::Ne
            | BinOp::LtS
            | BinOp::LeS
            | BinOp::GtS
            | BinOp::GeS
            | BinOp::LtU
            | BinOp::GeU => ValTy::I32,
            _ => ValTy::I64,
        };
        self.set(ty, Expr::Bin(op, ValTy::I64, a, b))
    }

    pub fn un(&mut self, op: UnOp, ty: ValTy, a: Operand) -> Local {
        let out = match op {
            UnOp::Eqz | UnOp::Wrap | UnOp::F64ToF32Bits => ValTy::I32,
            UnOp::F64ToF32 => ValTy::F32,
            UnOp::ExtendU | UnOp::ExtendS | UnOp::F64ToI64 | UnOp::F64Bits => ValTy::I64,
            UnOp::FNeg
            | UnOp::FAbs
            | UnOp::FFloor
            | UnOp::FCeil
            | UnOp::FSqrt
            | UnOp::I64ToF64
            | UnOp::F64FromBits
            | UnOp::F32BitsToF64
            | UnOp::F32ToF64 => ValTy::F64,
        };
        self.set(out, Expr::Un(op, ty, a))
    }

    pub fn load(&mut self, ty: MemTy, addr: Operand, offset: u32) -> Local {
        let vt = match ty {
            MemTy::I64 => ValTy::I64,
            MemTy::F64 => ValTy::F64,
            _ => ValTy::I32,
        };
        self.set(vt, Expr::Load { ty, addr, offset })
    }

    pub fn store(&mut self, ty: MemTy, addr: Operand, offset: u32, value: Operand) {
        self.emit(Inst::Store {
            ty,
            addr,
            offset,
            value,
        });
    }

    /// Call `callee`; its results land in new locals of `results`' types.
    pub fn call(&mut self, callee: Callee, args: Vec<Operand>, results: &[ValTy]) -> Vec<Local> {
        let rs: Vec<Local> = results.iter().map(|t| self.f.local(*t)).collect();
        self.emit(Inst::Call {
            callee,
            args,
            results: rs.clone(),
        });
        rs
    }

    pub fn call_fn(&mut self, name: &str, args: Vec<Operand>, results: &[ValTy]) -> Vec<Local> {
        self.call(Callee::Func(name.into()), args, results)
    }

    pub fn if_(&mut self, cond: Operand, then: impl FnOnce(&mut Self)) {
        self.if_else(cond, then, |_| {});
    }

    pub fn if_else(
        &mut self,
        cond: Operand,
        then: impl FnOnce(&mut Self),
        otherwise: impl FnOnce(&mut Self),
    ) {
        self.out.push(Vec::new());
        then(self);
        let t = self.out.pop().expect("then");
        self.out.push(Vec::new());
        otherwise(self);
        let o = self.out.pop().expect("else");
        self.emit(Inst::If {
            cond,
            then: t,
            otherwise: o,
        });
    }

    /// `block { body }`: inside, `Br(0)` leaves.
    pub fn block_(&mut self, body: impl FnOnce(&mut Self)) {
        self.out.push(Vec::new());
        body(self);
        let b = self.out.pop().expect("the body of the block");
        self.emit(Inst::Block(b));
    }

    /// `block { loop { body } }`: inside, `Br(1)` leaves and `Br(0)` goes round again.
    pub fn loop_(&mut self, body: impl FnOnce(&mut Self)) {
        self.out.push(Vec::new());
        body(self);
        let b = self.out.pop().expect("loop");
        self.emit(Inst::Block(vec![Inst::Loop(b)]));
    }

    pub fn ret(&mut self, vals: Vec<Operand>) {
        self.emit(Inst::Return(vals));
    }
}
