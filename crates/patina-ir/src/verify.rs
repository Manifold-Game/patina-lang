//! The PIR verifier: every local exists and has the type its use needs, every branch
//! has a target, and no host instruction is left once a host backend has run. Run after
//! every pass in tests; a failure is a compiler bug, never the creator's.

use crate::{Callee, Expr, Function, Inst, Module, Operand, ValTy};

pub fn verify_function(f: &Function, after_host: bool) -> Result<(), String> {
    let mut cx = Cx { f, after_host };
    cx.list(&f.body, 0).map_err(|e| format!("{}: {e}", f.name))
}

pub fn verify_module(m: &Module, after_host: bool) -> Result<(), String> {
    for f in &m.functions {
        verify_function(f, after_host)?;
        check_calls(m, &f.body).map_err(|e| format!("{}: {e}", f.name))?;
    }
    for e in &m.exports {
        if m.function(&e.func).is_none() {
            return Err(format!("export {} names no function {}", e.name, e.func));
        }
    }
    Ok(())
}

/// Every call of a body names a function or an import of the module, with its
/// count of arguments and results. The walk keeps its place in a stack of its own:
/// generated code nests about 770 deep at the parser's limit, and with the checks
/// and their messages in the recursion this was the deepest stack of the build.
fn check_calls(m: &Module, body: &[Inst]) -> Result<(), String> {
    let mut stack = vec![body.iter()];
    while let Some(top) = stack.last_mut() {
        let Some(i) = top.next() else {
            stack.pop();
            continue;
        };
        match i {
            Inst::Call { .. } => check_call(m, i)?,
            Inst::Block(b) | Inst::Loop(b) => stack.push(b.iter()),
            Inst::If {
                then, otherwise, ..
            } => {
                stack.push(otherwise.iter());
                stack.push(then.iter());
            }
            _ => {}
        }
    }
    Ok(())
}

fn check_call(m: &Module, i: &Inst) -> Result<(), String> {
    let Inst::Call {
        callee,
        args,
        results,
    } = i
    else {
        return Ok(());
    };
    let (params, res) = match callee {
        Callee::Func(name) => {
            let f = m
                .function(name)
                .ok_or_else(|| format!("no function {name}"))?;
            (f.params.len(), f.results.len())
        }
        Callee::Import { module, name } => {
            let im = m
                .imports
                .iter()
                .find(|x| &x.module == module && &x.name == name)
                .ok_or_else(|| format!("no import {module}#{name}"))?;
            (im.params.len(), im.results.len())
        }
    };
    if params != args.len() || res != results.len() {
        return Err(format!(
            "call to {callee:?}: {} args for {params} params, {} results for {res}",
            args.len(),
            results.len(),
        ));
    }
    Ok(())
}

struct Cx<'a> {
    f: &'a Function,
    after_host: bool,
}

impl Cx<'_> {
    fn ty(&self, o: &Operand) -> Result<ValTy, String> {
        match o {
            Operand::Local(l) => self
                .f
                .locals
                .get(l.0 as usize)
                .copied()
                .ok_or_else(|| format!("no local {}", l.0)),
            Operand::I32(_) | Operand::Data(_) | Operand::Global(_) => Ok(ValTy::I32),
            Operand::I64(_) => Ok(ValTy::I64),
            Operand::F64(_) => Ok(ValTy::F64),
            Operand::F32(_) => Ok(ValTy::F32),
        }
    }

    fn want(&self, o: &Operand, t: ValTy) -> Result<(), String> {
        let have = self.ty(o)?;
        if have != t {
            return Err(format!("{o:?} is {have:?}, wanted {t:?}"));
        }
        Ok(())
    }

    fn expr(&self, e: &Expr) -> Result<ValTy, String> {
        use crate::BinOp::*;
        Ok(match e {
            Expr::Op(o) => self.ty(o)?,
            Expr::Bin(op, t, a, b) => {
                self.want(a, *t)?;
                self.want(b, *t)?;
                match op {
                    Eq | Ne | LtS | LeS | GtS | GeS | LtU | GeU => ValTy::I32,
                    _ => *t,
                }
            }
            Expr::Un(op, t, a) => {
                self.want(a, *t)?;
                match op {
                    crate::UnOp::Eqz | crate::UnOp::Wrap | crate::UnOp::F64ToF32Bits => ValTy::I32,
                    crate::UnOp::F64ToF32 => ValTy::F32,
                    crate::UnOp::ExtendU
                    | crate::UnOp::ExtendS
                    | crate::UnOp::F64ToI64
                    | crate::UnOp::F64Bits => ValTy::I64,
                    crate::UnOp::FNeg
                    | crate::UnOp::FAbs
                    | crate::UnOp::FFloor
                    | crate::UnOp::FCeil
                    | crate::UnOp::FSqrt
                    | crate::UnOp::I64ToF64
                    | crate::UnOp::F64FromBits
                    | crate::UnOp::F32BitsToF64
                    | crate::UnOp::F32ToF64 => ValTy::F64,
                }
            }
            Expr::Load { ty, addr, .. } => {
                self.want(addr, ValTy::I32)?;
                match ty {
                    crate::MemTy::I64 => ValTy::I64,
                    crate::MemTy::F64 => ValTy::F64,
                    _ => ValTy::I32,
                }
            }
            Expr::MemorySize => ValTy::I32,
            Expr::MemoryGrow(o) => {
                self.want(o, ValTy::I32)?;
                ValTy::I32
            }
        })
    }

    /// A list of instructions. Only the kinds that hold lists are checked here, so
    /// a level of nesting costs this small frame (call K: generated code nests as
    /// deep as its source).
    fn list(&mut self, body: &[Inst], depth: u32) -> Result<(), String> {
        for i in body {
            match i {
                Inst::Block(b) | Inst::Loop(b) => self.list(b, depth + 1)?,
                Inst::If {
                    cond,
                    then,
                    otherwise,
                } => {
                    self.want(cond, ValTy::I32)?;
                    self.list(then, depth + 1)?;
                    self.list(otherwise, depth + 1)?;
                }
                other => self.inst(other, depth)?,
            }
        }
        Ok(())
    }

    /// One instruction that holds no list.
    fn inst(&mut self, i: &Inst, depth: u32) -> Result<(), String> {
        match i {
            Inst::Block(_) | Inst::Loop(_) | Inst::If { .. } => {}
            Inst::Set(l, e) => {
                let t = self.expr(e)?;
                self.want(&Operand::Local(*l), t)?;
            }
            Inst::SetGlobal(_, o) => self.want(o, ValTy::I32)?,
            Inst::Store {
                ty, addr, value, ..
            } => {
                self.want(addr, ValTy::I32)?;
                self.want(
                    value,
                    match ty {
                        crate::MemTy::I64 => ValTy::I64,
                        crate::MemTy::F64 => ValTy::F64,
                        _ => ValTy::I32,
                    },
                )?;
            }
            Inst::Copy { dst, src, len } => {
                for o in [dst, src, len] {
                    self.want(o, ValTy::I32)?;
                }
            }
            Inst::Zero { dst, len } => {
                for o in [dst, len] {
                    self.want(o, ValTy::I32)?;
                }
            }
            Inst::Call { args, results, .. } => {
                for a in args {
                    self.ty(a)?;
                }
                for r in results {
                    self.ty(&Operand::Local(*r))?;
                }
            }
            Inst::Br(d) => {
                if *d >= depth {
                    return Err(format!("br {d} at depth {depth}"));
                }
            }
            Inst::BrIf(c, d) => {
                self.want(c, ValTy::I32)?;
                if *d >= depth {
                    return Err(format!("br_if {d} at depth {depth}"));
                }
            }
            Inst::Return(vals) => {
                if vals.len() != self.f.results.len() {
                    return Err(format!("return of {} values", vals.len()));
                }
                for (v, t) in vals.iter().zip(&self.f.results) {
                    self.want(v, *t)?;
                }
            }
            Inst::Trap | Inst::Pos(_) => {}
            Inst::HostCall { .. }
            | Inst::Fault { .. }
            | Inst::Conserved { .. }
            | Inst::HostOp { .. }
            | Inst::Emit { .. }
            | Inst::RunBegin
            | Inst::RunEnd { .. } => {
                if self.after_host {
                    return Err(format!("a host instruction is left: {i:?}"));
                }
            }
        }
        Ok(())
    }
}
