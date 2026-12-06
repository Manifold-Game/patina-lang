//! A dependency's function that waits, started (`start bank.settle(3)`) or raced (an
//! arm of `wait first`) [X4, M3; lists-seams S4, S5].
//!
//! The checker writes such a call as a start, or a call, of a function of the
//! caller's own component whose index isn't known yet ([`PENDING`]), its one argument
//! the dependency's call as written. [`add`] makes that function, one for each
//! component and dependency function: it takes the entity the call is made on and
//! the call's arguments, makes the call and waits with it (a waiting
//! [`ExprKind::RemoteCall`], the host's `call-waiting`), and gives back what it gives.
//! Then the start or the race is of a function of the mod's own: the started `Task` is
//! the caller's to keep and `cancel()`, and a race's losing arm is cancelled as a
//! local call's is. Cancelling the caller's task cancels the call it is paused on, by
//! the engine's rule for a call between mods that waits.

use crate::Ty;
use crate::items::{HandlerParam, UnitSig};
use crate::thir::{BodyKind, Expr, ExprKind, Local, LocalId, Mut, Stmt, TypedBody, visit_mut};

/// The function index the checker writes before [`add`] has made the function.
pub const PENDING: usize = usize::MAX;

/// The function component `component` makes for its started or raced calls of the
/// dependency's function `callee` (its qualified name).
pub fn wrapper_name(component: &str, callee: &str) -> String {
    format!("{component}.{}~started", callee.replace(['.', ':'], "_"))
}

/// Make the function each pending start or call names, in the component of the
/// body it is written in, and give every pending start or call its index and its
/// arguments (the entity, then the call's own). The new functions, with their
/// bodies (the component's index, the function's, the body).
pub fn add(
    components: &mut [UnitSig],
    bodies: &mut [&mut TypedBody],
) -> Vec<(usize, usize, TypedBody)> {
    let mut out: Vec<(usize, usize, TypedBody)> = Vec::new();
    for body in bodies.iter_mut() {
        let ci = body.component_index as usize;
        visit_mut(&mut body.stmts, &mut |m| {
            let Mut::Expr(e) = m else { return };
            let (func, wrapper, args) = match &mut e.kind {
                ExprKind::Start {
                    func,
                    qualified,
                    args,
                    ..
                }
                | ExprKind::Call {
                    func,
                    qualified,
                    args,
                    ..
                } if *func == PENDING && args.len() == 1 => (func, qualified.clone(), args),
                _ => return,
            };
            let Some(Expr {
                kind:
                    ExprKind::RemoteCall {
                        entity,
                        component: dc,
                        func: df,
                        qualified: dq,
                        args: given,
                        waits,
                        ..
                    },
                range,
                ..
            }) = args.pop()
            else {
                return;
            };
            let found = components[ci]
                .fns
                .iter()
                .position(|f| f.qualified == wrapper);
            let wi = found.unwrap_or_else(|| {
                // The entity the call is made on: the host's carrier.
                let carrier = entity.ty;
                let (wi, made) = make(
                    components,
                    ci,
                    &wrapper,
                    (dc, df, &dq),
                    carrier,
                    waits,
                    range,
                );
                out.push((ci, wi, made));
                wi
            });
            *func = wi;
            args.push(*entity);
            args.extend(given);
        });
    }
    out
}

/// The function `wrapper` of component `ci`: dependency function `df` of component
/// `dc` called on the entity it is given, waited on, its result given back.
#[allow(clippy::too_many_arguments)]
fn make(
    components: &mut [UnitSig],
    ci: usize,
    wrapper: &str,
    (dc, df, dq): (u16, usize, &str),
    carrier: Ty,
    waits: Option<String>,
    at: patina_syntax::TextRange,
) -> (usize, TypedBody) {
    let f = components[dc as usize].fns[df].clone();
    let target = HandlerParam {
        name: "target".into(),
        name_range: at,
        label: None,
        ty: carrier,
        filter: None,
        with: Vec::new(),
        with_at: at.end,
        with_ranges: Vec::new(),
        default: None,
        held: None,
    };
    let mut sig = f.clone();
    sig.name = wrapper
        .rsplit_once('.')
        .map_or(wrapper, |(_, n)| n)
        .to_string();
    sig.qualified = wrapper.to_string();
    sig.public = false;
    sig.internal = false;
    sig.params = std::iter::once(target)
        .chain(f.params.iter().cloned())
        .collect();
    sig.fails = None;
    sig.waits = true;
    sig.waits_itself = false;
    sig.calls = Vec::new();
    sig.member_index = usize::MAX;
    sig.of_handler = None;
    sig.wait_at = None;
    sig.default_of = None;
    sig.timer = None;
    sig.getter = None;
    sig.held = None;
    sig.rest = false;
    let comp = &mut components[ci];
    let wi = comp.fns.len();
    comp.fns.push(sig.clone());

    let locals: Vec<Local> = sig
        .params
        .iter()
        .map(|p| Local {
            name: p.name.clone(),
            ty: p.ty,
            mutable: false,
            range: at,
        })
        .collect();
    let local = |i: usize| Expr {
        kind: ExprKind::Local(LocalId(i as u32)),
        ty: locals[i].ty,
        range: at,
    };
    let call = Expr {
        kind: ExprKind::RemoteCall {
            entity: Box::new(local(0)),
            component: dc,
            func: df,
            qualified: dq.to_string(),
            args: (1..locals.len()).map(local).collect(),
            fails: None,
            waits: Some(waits.unwrap_or_else(|| format!("{dq}()"))),
        },
        ty: f.ret,
        range: at,
    };
    let stmts = if f.ret == Ty::Unit {
        vec![Stmt::Expr(call)]
    } else {
        vec![Stmt::Return {
            value: Some(call),
            range: at,
        }]
    };
    let body = TypedBody {
        qualified: wrapper.to_string(),
        component: comp.name.clone(),
        component_index: ci as u16,
        kind: BodyKind::Fn,
        event: String::new(),
        params: (0..locals.len() as u32).map(LocalId).collect(),
        locals,
        ret: f.ret,
        fails: None,
        stmts,
        range: at,
        header: at,
    };
    (wi, body)
}
