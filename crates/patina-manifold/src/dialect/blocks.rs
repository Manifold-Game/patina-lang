//! Blocks [B4]: the check a block timer's code opens with, when it reads only the
//! world: a function the compiler makes of it ([`world_check_body`]), which the
//! block system asks once for the type's blocks due in one world in one tick.

use patina_sema::prelude::HostPrelude;
use patina_sema::thir::{Expr, TypedBody};

/// The name of the function the compiler makes for the world check a block timer's
/// code opens with ([`world_check`]): the timer's handler's name and `#check`
/// (`Bloom.every ~grow_time#check`), a name no function of a component can have.
pub fn world_check_name(handler: &str) -> String {
    format!("{handler}#check")
}

/// The check a block timer's code opens with, when it reads only the world: the
/// condition of a first statement `if … { return }` with no `else`, made of the
/// world's own values (`world.clock.is_night`, `world.clock.now`: a `host let` on
/// the world or on a value the world gives that is nothing but a scope, like its
/// clock), values written out, and `!`, `&&`, `||`, `min`, `max` and the
/// comparisons. Nothing in it can fail, and it reads nothing of the block, its
/// settings or the run, so every block of the type due in one world in one tick
/// gets the same answer: it can be checked once for them all (the engine note of
/// [B4]).
///
/// `None` for any other opening, or a check that reads anything else.
pub fn world_check<'a>(body: &'a TypedBody, prelude: &HostPrelude) -> Option<&'a Expr> {
    use patina_sema::thir::Stmt;
    let Some(Stmt::If {
        cond,
        then,
        otherwise,
        ..
    }) = body.stmts.first()
    else {
        return None;
    };
    let returns = matches!(then.as_slice(), [Stmt::Return { value: None, .. }]);
    (returns && otherwise.is_empty() && reads_only_the_world(cond, prelude)).then_some(cond)
}

/// The function [`world_check`]'s check is made into: of the timer's component,
/// named [`world_check_name`], taking nothing and giving whether the timer's code
/// would return there (`true`: its blocks in that world do nothing this tick).
pub fn world_check_body(
    timer_code: &TypedBody,
    handler: &str,
    prelude: &HostPrelude,
) -> Option<TypedBody> {
    use patina_sema::thir::{BodyKind, Stmt, TypedBody};
    let cond = world_check(timer_code, prelude)?;
    Some(TypedBody {
        qualified: world_check_name(handler),
        component: timer_code.component.clone(),
        component_index: timer_code.component_index,
        kind: BodyKind::Fn,
        event: String::new(),
        locals: Vec::new(),
        params: Vec::new(),
        ret: patina_sema::ty::Ty::Bool,
        fails: None,
        stmts: vec![Stmt::Return {
            value: Some(cond.clone()),
            range: cond.range,
        }],
        range: cond.range,
        header: timer_code.header,
    })
}

/// Whether `e` reads only the world, and nothing in it can fail ([`world_check`]).
fn reads_only_the_world(e: &Expr, prelude: &HostPrelude) -> bool {
    use patina_sema::thir::{BinOp, ExprKind as K, UnOp};
    match &e.kind {
        K::Int(_) | K::Float(_) | K::Bool(_) | K::Str(_) | K::EnumCase(..) => true,
        K::Unary(UnOp::Not, x) => reads_only_the_world(x, prelude),
        // A number written below zero.
        K::Unary(UnOp::Neg, x) => matches!(x.kind, K::Int(_) | K::Float(_)),
        K::Binary(op, a, b) => {
            matches!(
                op,
                BinOp::Eq
                    | BinOp::Ne
                    | BinOp::Lt
                    | BinOp::Le
                    | BinOp::Gt
                    | BinOp::Ge
                    | BinOp::And
                    | BinOp::Or
                    | BinOp::Min
                    | BinOp::Max
            ) && reads_only_the_world(a, prelude)
                && reads_only_the_world(b, prelude)
        }
        K::HostCall { .. } => world_value(e, prelude),
        _ => false,
    }
}

/// Whether `e` is `world`, or a `host let` read on a value that is only a scope of
/// it (`world.clock`, `world.clock.is_night`).
fn world_value(e: &Expr, prelude: &HostPrelude) -> bool {
    use patina_sema::prelude::MemberKind;
    use patina_sema::thir::ExprKind as K;
    let K::HostCall {
        binding,
        receiver,
        args,
        missing: None,
    } = &e.kind
    else {
        return false;
    };
    if !args.is_empty() {
        return false;
    }
    if prelude.global("world").is_some_and(|w| w.id == *binding) {
        return true;
    }
    let Some(m) = prelude.binding(*binding) else {
        return false;
    };
    let scope = matches!(receiver.ty, patina_sema::ty::Ty::Host(h) if h.repr == patina_sema::ty::Repr::Unit);
    m.kind == MemberKind::Let
        && m.fails.is_none()
        && !m.pending
        && m.target.is_some()
        && scope
        && world_value(receiver, prelude)
}
