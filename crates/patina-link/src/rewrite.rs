//! Rewriting a body's instructions one at a time, at any depth: how a backend turns
//! the host instructions lowering leaves (`Inst::HostCall`, `Inst::Fault`,
//! `Inst::HostOp` and the rest) into calls before code generation.

use patina_ir::{Callee, Inst, Operand};

use crate::entries::FAIL_HERE;

/// `body` with every instruction that holds no others rewritten by `flat`, which
/// pushes what the instruction becomes onto its second argument (the instruction
/// itself, to keep it). Blocks, loops and `if`s keep their shape around their
/// rewritten contents.
///
/// The walk keeps its own stack rather than recursing: generated code nests as deep
/// as its source (call K: 256 levels), and a frame of the caller's per level would
/// overflow a thread's stack in a debug build. `flat` is called from one frame, so
/// a backend's rewrite of one instruction costs its stack once.
pub fn rewrite<E>(
    body: Vec<Inst>,
    mut flat: impl FnMut(Inst, &mut Vec<Inst>) -> Result<(), E>,
) -> Result<Vec<Inst>, E> {
    /// What the instructions being rewritten become when they are done.
    enum Wrap {
        /// The whole body.
        Root,
        Block,
        Loop,
        /// An `if`'s first branch: its second is still to do.
        Then {
            cond: Operand,
            otherwise: Vec<Inst>,
        },
        /// An `if`'s second branch.
        Else {
            cond: Operand,
            then: Vec<Inst>,
        },
    }
    struct Level {
        rest: std::vec::IntoIter<Inst>,
        out: Vec<Inst>,
        wrap: Wrap,
    }
    let level = |body: Vec<Inst>, wrap: Wrap| Level {
        out: Vec::with_capacity(body.len()),
        rest: body.into_iter(),
        wrap,
    };
    let mut stack = vec![level(body, Wrap::Root)];
    loop {
        let top = stack.last_mut().expect("the root is popped only to return");
        match top.rest.next() {
            Some(Inst::Block(b)) => stack.push(level(b, Wrap::Block)),
            Some(Inst::Loop(b)) => stack.push(level(b, Wrap::Loop)),
            Some(Inst::If {
                cond,
                then,
                otherwise,
            }) => stack.push(level(then, Wrap::Then { cond, otherwise })),
            Some(other) => flat(other, &mut top.out)?,
            None => {
                let done = stack.pop().expect("it was the top");
                let inst = match done.wrap {
                    Wrap::Root => return Ok(done.out),
                    Wrap::Block => Inst::Block(done.out),
                    Wrap::Loop => Inst::Loop(done.out),
                    Wrap::Then { cond, otherwise } => {
                        stack.push(level(
                            otherwise,
                            Wrap::Else {
                                cond,
                                then: done.out,
                            },
                        ));
                        continue;
                    }
                    Wrap::Else { cond, then } => Inst::If {
                        cond,
                        then,
                        otherwise: done.out,
                    },
                };
                stack
                    .last_mut()
                    .expect("only the root has no parent")
                    .out
                    .push(inst);
            }
        }
    }
}

/// Each trap in `body` says `said` first ([`FAIL_HERE`]): a run that traps (out of
/// memory, say) ends with the reason a backend gives, not a bare trap.
pub fn say_at_traps(body: &mut Vec<Inst>, said: &(Operand, Operand)) {
    let mut out = Vec::with_capacity(body.len() + 1);
    for mut inst in std::mem::take(body) {
        match &mut inst {
            Inst::If {
                then, otherwise, ..
            } => {
                say_at_traps(then, said);
                say_at_traps(otherwise, said);
            }
            Inst::Trap => out.push(Inst::Call {
                callee: Callee::Func(FAIL_HERE.into()),
                args: vec![said.0.clone(), said.1.clone()],
                results: vec![],
            }),
            _ => {}
        }
        out.push(inst);
    }
    *body = out;
}
