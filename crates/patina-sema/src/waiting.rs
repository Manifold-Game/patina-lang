//! Another mod's call of a function that waits [X4, M3; crossmod-1 W], the callee's
//! half.
//!
//! The host's `call-waiting` runs the function's entry inside the caller's run. A
//! function that waits answers from a task of its own mod: the entry starts the task,
//! hands it to the host (`wait-in`), and answers nothing yet. The task's end gives the
//! caller its result (`finish-waiting`), and wakes the caller.
//!
//! A task's record holds only its stack, so the task that continues a waiting call is
//! one whose outermost frame says so: two functions the compiler makes for each such
//! `pub fn` `F` of a `pub component`, as typed code of the component, lowered with
//! the mod's own:
//!
//! - `F~begin(params) -> task`: `start F~waits(params)`, what the entry calls;
//! - `F~waits(params)`: `let r = F(params)`, a call that waits, then `r` handed to
//!   the backend's [`finish_entry`], which ends the task with it.
//!
//! A function that waits can't fail [A2], so nothing here carries a failure.

use crate::items::{ComponentSig, FnSig};
use crate::thir::{BodyKind, Expr, ExprKind, Local, LocalId, Stmt, TypedBody};
use crate::ty::Ty;

/// The function the entry calls: it starts the task.
pub fn begin_name(qualified: &str) -> String {
    format!("{qualified}~begin")
}

/// The task's outermost function.
pub fn wrapper_name(qualified: &str) -> String {
    format!("{qualified}~waits")
}

/// The backend's function that ends the task with the result:
/// `(ctx, handle, id, results…)`.
pub fn finish_entry(qualified: &str) -> String {
    format!("patina.waits.finish.{qualified}")
}

/// Whether `f` of `c` answers another mod's call, or the host's, from a task: a
/// `pub fn` (or an `internal fn`, the host's to call) that waits, of one of the mod's
/// own `pub` components.
pub fn served(c: &ComponentSig, f: &FnSig) -> bool {
    c.is_component()
        && c.public
        && c.foreign.is_none()
        && (f.public || f.internal)
        && f.waits
        && f.fails.is_none()
        && f.getter.is_none()
        && f.held.is_none()
}

/// Whether `f` of `c` can answer from a task a call the mod's own code makes on
/// another entity (`bell.Bell.toll(3)`, where `toll` waits) [M3; patina-1.0.md 166]:
/// a `pub` or `internal` function that waits, of one of the mod's own components,
/// whatever that component's `pub`. The caller starts its task in the module, and
/// waits on the task's key as a caller across mods does.
pub fn answers_another_entity(c: &ComponentSig, f: &FnSig) -> bool {
    c.is_component()
        && c.foreign.is_none()
        && (f.public || f.internal)
        && f.waits
        && f.fails.is_none()
        && f.getter.is_none()
        && f.held.is_none()
}

/// Whether `f` of `c` answers its callers from a task of its own: [`add`] made its
/// two functions, for another mod's call ([`served`]) or for another entity's of
/// the mod's own ([`answers_another_entity`]).
pub fn answers_from_task(c: &ComponentSig, f: &FnSig) -> bool {
    let wrapper = wrapper_name(&f.qualified);
    c.foreign.is_none() && c.fns.iter().any(|g| g.qualified == wrapper)
}

/// The two functions for each function another mod may call and wait on, or the
/// mod's own code waits on from another entity (`waited`), added to its component,
/// with their bodies (the component's index, the function's, the body). `body_of`
/// gives a function's checked body, whose place the new ones take.
pub fn add(
    components: &mut [ComponentSig],
    body_of: &dyn Fn(usize, usize) -> Option<TypedBody>,
    waited: &dyn Fn(usize, usize) -> bool,
) -> Vec<(usize, usize, TypedBody)> {
    let mut out = Vec::new();
    for (ci, comp) in components.iter_mut().enumerate() {
        let served: Vec<usize> = (0..comp.fns.len())
            .filter(|&fi| {
                served(comp, &comp.fns[fi])
                    || (answers_another_entity(comp, &comp.fns[fi]) && waited(ci, fi))
            })
            .collect();
        for fi in served {
            let Some(body) = body_of(ci, fi) else {
                continue;
            };
            let f = comp.fns[fi].clone();
            let n = f.params.len();
            // The wrapper: the function's call, waiting, then the end of the task.
            let mut wrapper = f.clone();
            wrapper.name = format!("{}~waits", f.name);
            wrapper.qualified = wrapper_name(&f.qualified);
            wrapper.public = false;
            wrapper.internal = false;
            wrapper.ret = Ty::Unit;
            wrapper.waits = true;
            wrapper.waits_itself = false;
            wrapper.calls = vec![(None, f.name.clone())];
            wrapper.member_index = usize::MAX;
            wrapper.of_handler = None;
            wrapper.wait_at = None;
            wrapper.default_of = None;
            wrapper.timer = None;
            let mut begin = wrapper.clone();
            begin.name = format!("{}~begin", f.name);
            begin.qualified = begin_name(&f.qualified);
            begin.ret = Ty::Task;
            begin.waits = false;
            begin.calls = Vec::new();
            let wi = comp.fns.len();
            comp.fns.push(wrapper.clone());
            comp.fns.push(begin.clone());
            let bi = wi + 1;

            let mut locals: Vec<Local> = body
                .params
                .iter()
                .map(|p| body.locals[p.0 as usize].clone())
                .collect();
            let params: Vec<LocalId> = (0..n as u32).map(LocalId).collect();
            let at = body.header;
            let arg = |i: usize, locals: &[Local]| Expr {
                kind: ExprKind::Local(LocalId(i as u32)),
                ty: locals[i].ty,
                range: at,
            };
            let args: Vec<Expr> = (0..n).map(|i| arg(i, &locals)).collect();
            let call = Expr {
                kind: ExprKind::Call {
                    component: ci as u16,
                    func: fi,
                    qualified: f.qualified.clone(),
                    args: args.clone(),
                    fails: None,
                    waits: Some(format!("{}()", f.qualified)),
                },
                ty: f.ret,
                range: at,
            };
            let finish = |given: Vec<Expr>| {
                Stmt::Expr(Expr {
                    kind: ExprKind::Call {
                        component: ci as u16,
                        func: wi,
                        qualified: finish_entry(&f.qualified),
                        args: given,
                        fails: None,
                        waits: None,
                    },
                    ty: Ty::Unit,
                    range: at,
                })
            };
            let mut stmts = Vec::new();
            if f.ret == Ty::Unit {
                stmts.push(Stmt::Expr(call));
                stmts.push(finish(Vec::new()));
            } else {
                let r = LocalId(locals.len() as u32);
                locals.push(Local {
                    name: "result".into(),
                    ty: f.ret,
                    mutable: false,
                    range: at,
                });
                stmts.push(Stmt::Let {
                    local: r,
                    init: call,
                    range: at,
                });
                stmts.push(finish(vec![Expr {
                    kind: ExprKind::Local(r),
                    ty: f.ret,
                    range: at,
                }]));
            }
            out.push((
                ci,
                wi,
                TypedBody {
                    qualified: wrapper.qualified.clone(),
                    component: comp.name.clone(),
                    component_index: ci as u16,
                    kind: BodyKind::Fn,
                    event: String::new(),
                    locals: locals.clone(),
                    params: params.clone(),
                    ret: Ty::Unit,
                    fails: None,
                    stmts,
                    range: body.range,
                    header: body.header,
                },
            ));
            // The beginning: the task started, its id given back.
            let begin_locals: Vec<Local> = locals[..n].to_vec();
            let start = Expr {
                kind: ExprKind::Start {
                    component: ci as u16,
                    func: wi,
                    qualified: wrapper.qualified.clone(),
                    args,
                    params: begin_locals.iter().map(|l| l.ty).collect(),
                },
                ty: Ty::Task,
                range: at,
            };
            out.push((
                ci,
                bi,
                TypedBody {
                    qualified: begin.qualified.clone(),
                    component: comp.name.clone(),
                    component_index: ci as u16,
                    kind: BodyKind::Fn,
                    event: String::new(),
                    locals: begin_locals,
                    params,
                    ret: Ty::Task,
                    fails: None,
                    stmts: vec![Stmt::Return {
                        value: Some(start),
                        range: at,
                    }],
                    range: body.range,
                    header: body.header,
                },
            ));
        }
    }
    out
}
