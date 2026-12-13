//! P0825: a `while` whose turns wait, but whose condition nothing can change, so
//! it repeats forever (`while fuel > 0 { print("burning"); wait 1s }`, the
//! `fuel -= 1` forgotten).
//!
//! A loop that never waits and can't end is the error P0821, worked out as one body
//! is checked. A loop that waits lets the rest of the world run between its turns,
//! so what its condition reads may change outside it: this pass sees every body of
//! the mod at once, and warns only when it is sure nothing can.
//!
//! **It errs on the side of saying nothing.** It warns only when the condition reads
//! nothing but locals, the unit's own plain vars (no modifier: nothing the host
//! keeps, sends or restores), its settings and literals, and reads at least one
//! local or var (`while true` repeats on purpose); the loop's own code leaves it in
//! no way (`break`, `return`, `fail`, `?? return`, a call that can fail); none of
//! the locals is written in the loop; and none of the vars is written anywhere in
//! the mod, by any handler, function or `upgrade`, since any of them may run while
//! the loop waits. A host read, a call, another unit's state, the world, a field:
//! any of those in the condition might change from outside, and it says nothing.

use std::collections::BTreeSet;

use crate::diag::Diagnostic;
use crate::items::{Audience, UnitSig};
use crate::thir::{ExprKind, LocalId, Node, Place, Stmt, TypedBody, walk};
use crate::ty::Ty;
use patina_syntax::TextRange;

/// One body of the mod: the unit it is of, the code, and the file it is in.
pub struct BodyIn<'a> {
    pub unit: usize,
    pub body: &'a TypedBody,
    pub file: &'a str,
}

/// P0825 for each `while` in `bodies` that waits and can never end.
pub fn check(units: &[UnitSig], bodies: &[BodyIn<'_>]) -> Vec<Diagnostic> {
    // Every var some code of the mod may write: a unit's index and the var's.
    let mut written: BTreeSet<(usize, usize)> = BTreeSet::new();
    for b in bodies {
        walk(&b.body.stmts, &mut |n| {
            if let Node::Stmt(Stmt::Assign {
                place: Place::Var(i),
                ..
            }) = n
            {
                written.insert((b.unit, *i));
            }
            true
        });
    }
    let mut out: Vec<Diagnostic> = Vec::new();
    let mut said: BTreeSet<(String, u32)> = BTreeSet::new();
    for b in bodies {
        let Some(unit) = units.get(b.unit) else {
            continue;
        };
        walk(&b.body.stmts, &mut |n| {
            if let Node::Stmt(Stmt::While {
                cond,
                body,
                step,
                range,
            }) = n
                && step.is_empty()
                && let Some(names) = stuck(unit, b, &written, cond, body)
                && said.insert((b.file.to_string(), range.start))
            {
                out.push(warning(*range, &names).in_file(b.file));
            }
            true
        });
    }
    out
}

/// The names a `while`'s condition reads, with their types, when the loop waits
/// and nothing can change them; None when something might, or the loop can leave.
fn stuck(
    unit: &UnitSig,
    b: &BodyIn<'_>,
    written: &BTreeSet<(usize, usize)>,
    cond: &crate::thir::Expr,
    body: &[Stmt],
) -> Option<Vec<(String, Ty)>> {
    // What the condition reads: only what holds still unless code writes it.
    let mut locals: Vec<LocalId> = Vec::new();
    let mut vars: Vec<usize> = Vec::new();
    let mut fixed = true;
    let as_stmt = [Stmt::Expr(cond.clone())];
    walk(&as_stmt, &mut |n| {
        if let Node::Expr(e) = n {
            match &e.kind {
                ExprKind::Local(id) => locals.push(*id),
                ExprKind::Var(i) => vars.push(*i),
                ExprKind::Int(_)
                | ExprKind::Float(_)
                | ExprKind::Bool(_)
                | ExprKind::Str(_)
                | ExprKind::EnumCase(..)
                | ExprKind::Setting(_)
                | ExprKind::Binary(..)
                | ExprKind::Unary(..) => {}
                _ => fixed = false,
            }
        }
        fixed
    });
    if !fixed || (locals.is_empty() && vars.is_empty()) {
        return None;
    }
    // A var the host keeps, sends or restores, or one some code writes, may change
    // while the loop waits.
    let plain = |i: usize| {
        unit.vars
            .get(i)
            .is_some_and(|v| v.audience == Audience::Authority && !v.persist && v.held.is_none())
    };
    if vars
        .iter()
        .any(|&i| !plain(i) || written.contains(&(b.unit, i)))
    {
        return None;
    }
    // The loop waits, can't leave but by its condition, and writes none of the
    // locals.
    let mut waits = false;
    let mut leaves = false;
    walk(body, &mut |n| {
        match n {
            Node::Stmt(Stmt::Return { .. } | Stmt::Fail { .. } | Stmt::Break { .. }) => {
                leaves = true
            }
            Node::Stmt(Stmt::Assign {
                place: Place::Local(id),
                ..
            }) if locals.contains(id) => leaves = true,
            Node::Stmt(_) => {}
            Node::Expr(e) => match &e.kind {
                ExprKind::Wait(_) => waits = true,
                ExprKind::Call {
                    fails, waits: w, ..
                } => {
                    if fails.is_some() {
                        leaves = true;
                    }
                    if w.is_some() {
                        waits = true;
                    }
                }
                ExprKind::RemoteCall {
                    fails, waits: w, ..
                } => {
                    if fails.is_some() {
                        leaves = true;
                    }
                    if w.is_some() {
                        waits = true;
                    }
                }
                ExprKind::TraitCall { fails, .. } if fails.is_some() => leaves = true,
                ExprKind::OrExit { .. } | ExprKind::OptExit { .. } | ExprKind::Try(_) => {
                    leaves = true
                }
                _ => {}
            },
        }
        !leaves
    });
    if leaves || !waits {
        return None;
    }
    let mut names: Vec<(String, Ty)> = Vec::new();
    let read = locals
        .iter()
        .filter_map(|id| b.body.locals.get(id.0 as usize).map(|l| (&l.name, l.ty)))
        .chain(
            vars.iter()
                .filter_map(|&i| unit.vars.get(i).map(|v| (&v.name, v.ty))),
        );
    for (name, ty) in read {
        if !names.iter().any(|(n, _)| n == name) {
            names.push((name.clone(), ty));
        }
    }
    Some(names)
}

fn warning(range: TextRange, names: &[(String, Ty)]) -> Diagnostic {
    let at = TextRange::new(range.start, range.start + "while".len() as u32);
    let listed = names
        .iter()
        .map(|(n, _)| format!("`{n}`"))
        .collect::<Vec<_>>()
        .join(" or ");
    let change = match &names[0] {
        (first, Ty::Int) => format!("change `{first}` inside the loop, as in `{first} -= 1`"),
        (first, _) => format!("change `{first}` inside the loop"),
    };
    Diagnostic::warning(
        "P0825",
        at,
        format!("nothing changes {listed}, so this loop never ends"),
    )
    .help(format!(
        "{change}, so that the loop can end; to repeat for as long as the game runs, write `while true`"
    ))
}
