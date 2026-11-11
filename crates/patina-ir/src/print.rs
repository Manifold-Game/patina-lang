//! A readable dump of PIR, for snapshot tests and `patina build --emit pir`.

use std::fmt::Write as _;

use crate::{Callee, Expr, Function, Inst, Operand};

pub fn function(f: &Function) -> String {
    let mut out = String::new();
    let params: Vec<String> = f
        .params
        .iter()
        .enumerate()
        .map(|(i, t)| format!("%{i}: {t:?}"))
        .collect();
    let _ = writeln!(
        out,
        "fn {}({}) -> {:?} {{",
        f.name,
        params.join(", "),
        f.results
    );
    list(&mut out, &f.body, 1);
    out.push_str("}\n");
    out
}

fn op(o: &Operand) -> String {
    match o {
        Operand::Local(l) => format!("%{}", l.0),
        Operand::I32(n) => format!("{n}i32"),
        Operand::I64(n) => format!("{n}i64"),
        Operand::F64(b) => format!("{}f64", f64::from_bits(*b)),
        Operand::F32(b) => format!("{}f32", f32::from_bits(*b)),
        Operand::Data(d) => format!("@data{}", d.0),
        Operand::Global(g) => format!("$g{}", g.0),
    }
}

fn ops(v: &[Operand]) -> String {
    v.iter().map(op).collect::<Vec<_>>().join(", ")
}

fn expr(e: &Expr) -> String {
    match e {
        Expr::Op(o) => op(o),
        Expr::Bin(b, t, x, y) => format!("{b:?}.{t:?} {}, {}", op(x), op(y)),
        Expr::Un(u, t, x) => format!("{u:?}.{t:?} {}", op(x)),
        Expr::Load { ty, addr, offset } => format!("load.{ty:?} {}+{offset}", op(addr)),
        Expr::MemorySize => "memory.size".into(),
        Expr::MemoryGrow(o) => format!("memory.grow {}", op(o)),
    }
}

fn list(out: &mut String, body: &[Inst], depth: usize) {
    let pad = "  ".repeat(depth);
    for i in body {
        match i {
            Inst::Set(l, e) => {
                let _ = writeln!(out, "{pad}%{} = {}", l.0, expr(e));
            }
            Inst::SetGlobal(g, o) => {
                let _ = writeln!(out, "{pad}$g{} = {}", g.0, op(o));
            }
            Inst::Store {
                ty,
                addr,
                offset,
                value,
            } => {
                let _ = writeln!(
                    out,
                    "{pad}store.{ty:?} {}+{offset}, {}",
                    op(addr),
                    op(value)
                );
            }
            Inst::Copy { dst, src, len } => {
                let _ = writeln!(out, "{pad}copy {} <- {} ({})", op(dst), op(src), op(len));
            }
            Inst::Call {
                callee,
                args,
                results,
            } => {
                let name = match callee {
                    Callee::Func(n) => n.clone(),
                    Callee::Import { module, name } => format!("{module}#{name}"),
                };
                let rs: Vec<String> = results.iter().map(|r| format!("%{}", r.0)).collect();
                let _ = writeln!(out, "{pad}[{}] = call {name}({})", rs.join(", "), ops(args));
            }
            Inst::Block(b) => {
                let _ = writeln!(out, "{pad}block {{");
                list(out, b, depth + 1);
                let _ = writeln!(out, "{pad}}}");
            }
            Inst::Loop(b) => {
                let _ = writeln!(out, "{pad}loop {{");
                list(out, b, depth + 1);
                let _ = writeln!(out, "{pad}}}");
            }
            Inst::If {
                cond,
                then,
                otherwise,
            } => {
                let _ = writeln!(out, "{pad}if {} {{", op(cond));
                list(out, then, depth + 1);
                if !otherwise.is_empty() {
                    let _ = writeln!(out, "{pad}}} else {{");
                    list(out, otherwise, depth + 1);
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Inst::Br(d) => {
                let _ = writeln!(out, "{pad}br {d}");
            }
            Inst::BrIf(c, d) => {
                let _ = writeln!(out, "{pad}br_if {} {d}", op(c));
            }
            Inst::Return(v) => {
                let _ = writeln!(out, "{pad}return {}", ops(v));
            }
            Inst::Trap => {
                let _ = writeln!(out, "{pad}trap");
            }
            Inst::Pos(p) => {
                let _ = writeln!(out, "{pad}# line {}:{}", p.line, p.col);
            }
            Inst::Amount { op, args, results } => {
                let rs: Vec<String> = results.iter().map(|r| format!("%{}", r.0)).collect();
                let _ = writeln!(
                    out,
                    "{pad}[{}] = amount {op:?}({})",
                    rs.join(", "),
                    ops(args)
                );
            }
            Inst::Emit {
                component,
                event,
                public,
                subject,
            } => {
                let _ = writeln!(
                    out,
                    "{pad}emit {component}.{event} public={public} on {subject:?}"
                );
            }
            Inst::RunBegin => {
                let _ = writeln!(out, "{pad}run begin");
            }
            Inst::RunEnd { ok } => {
                let _ = writeln!(out, "{pad}run end ok={ok:?}");
            }
            Inst::HostCall {
                binding,
                args,
                results,
            } => {
                let rs: Vec<String> = results.iter().map(|r| format!("%{}", r.0)).collect();
                let _ = writeln!(
                    out,
                    "{pad}[{}] = host#{}({})",
                    rs.join(", "),
                    binding.0,
                    ops(args)
                );
            }
            Inst::Fault {
                site,
                reason,
                subject,
            } => {
                let _ = writeln!(
                    out,
                    "{pad}fault site{site} {reason:?} about {}",
                    subject.as_ref().map_or("-".into(), op)
                );
            }
        }
    }
}
