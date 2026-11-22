//! A mod's own generic functions, one copy per struct type [X3; generics per type].
//!
//! A function of the mod whose parameter is a trait that structs offer (`fn
//! add(s: Shape)`) is generic. A call that passes it a struct (`add(Square(side:
//! 3))`) calls the function's copy for that struct, `Board.add#Square`: the struct
//! is passed as itself, and inside the copy each call of a trait function on the
//! parameter (`s.area()`) is a direct call of that struct's own function. That is
//! dec:1543's promise for a call on a struct value, static dispatch with no table,
//! kept inside generic functions too (the owner's call, 2026-11-20).
//!
//! The function itself, which takes a trait value (a struct's name and its bytes)
//! and branches on the name, stays for what has no struct type where it is called:
//! a trait value held in a field or a list, a call on another entity, a `start`.
//! A function that waits has no copies (a paused call is found again by its
//! function's own name).
//!
//! Copies are made from the generic function's checked body, not checked again:
//! the generic check already holds the body to what the trait promises.
//!
//! No limit on the number of copies is needed: a copy is named by struct types the
//! mod declares (no struct is generic), so the copies a mod can have are at most its
//! generic functions times the structs offering each trait parameter, and making
//! one only asks for copies among those.

use crate::items::{ComponentSig, Holder};
use crate::thir::{Expr, ExprKind, LocalId, Mut, Place, Stmt, TypedBody, visit_mut, walk};
use crate::ty::Ty;

/// A copy of a generic function a call asks for: the function, the copy's name,
/// and the struct type each trait parameter (by its place) is given.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub component: u16,
    pub func: usize,
    pub qualified: String,
    pub structs: Vec<(usize, Ty)>,
}

/// The name of the copy of `qualified` for `structs`, in the order of the trait
/// parameters: `Board.add#Square`, `Board.pair#Square,Rect`.
pub fn instance_name(qualified: &str, structs: &[String]) -> String {
    format!("{qualified}#{}", structs.join(","))
}

/// The places of a function's trait parameters, when it has copies: a function of
/// the mod that doesn't wait and takes no rest of values.
fn trait_params(components: &[ComponentSig], component: u16, func: usize) -> Vec<usize> {
    let Some(c) = components.get(usize::from(component)) else {
        return Vec::new();
    };
    let Some(f) = c.fns.get(func) else {
        return Vec::new();
    };
    // A dependency's function has no copies here: its mod takes the value by its
    // struct's name and bytes [lists-seams S3].
    if f.waits || f.rest || c.foreign.is_some() {
        return Vec::new();
    }
    f.params
        .iter()
        .enumerate()
        .filter(|(_, p)| matches!(p.ty, Ty::Trait(_)))
        .map(|(i, _)| i)
        .collect()
}

/// A call of a generic function given a struct for each trait parameter becomes a
/// call of the copy for those structs, each struct passed as itself.
pub fn instantiate_call(components: &[ComponentSig], e: &mut Expr) {
    let ExprKind::Call {
        component,
        func,
        qualified,
        args,
        ..
    } = &mut e.kind
    else {
        return;
    };
    let at = trait_params(components, *component, *func);
    let sig = &components[usize::from(*component)].fns[*func];
    if at.is_empty() || *qualified != sig.qualified || args.len() != sig.params.len() {
        return;
    }
    let mut names = Vec::new();
    for &i in &at {
        match &args[i].kind {
            ExprKind::ToTrait { value, .. } => match value.ty {
                Ty::Struct(s) => names.push(s.name.clone()),
                _ => return,
            },
            _ => return,
        }
    }
    *qualified = instance_name(qualified, &names);
    for &i in &at {
        let hole = Expr {
            kind: ExprKind::Error,
            ty: Ty::Error,
            range: e.range,
        };
        let arg = std::mem::replace(&mut args[i], hole);
        let ExprKind::ToTrait { value, .. } = arg.kind else {
            unreachable!("checked above")
        };
        args[i] = *value;
    }
}

/// The copies the calls in `stmts` ask for.
pub fn requests(components: &[ComponentSig], stmts: &[Stmt]) -> Vec<Request> {
    let mut out = Vec::new();
    walk(stmts, &mut |n| {
        if let crate::thir::Node::Expr(Expr {
            kind:
                ExprKind::Call {
                    component,
                    func,
                    qualified,
                    args,
                    ..
                },
            ..
        }) = n
        {
            let at = trait_params(components, *component, *func);
            let sig = &components[usize::from(*component)].fns[*func];
            if !at.is_empty() && *qualified != sig.qualified {
                let structs = at
                    .iter()
                    .filter_map(|&i| Some((i, args.get(i)?.ty)))
                    .collect();
                let r = Request {
                    component: *component,
                    func: *func,
                    qualified: qualified.clone(),
                    structs,
                };
                if !out.contains(&r) {
                    out.push(r);
                }
            }
        }
        true
    });
    out
}

/// The holder of struct `s`'s functions, and its function `name`.
fn struct_fn(components: &[ComponentSig], s: Ty, name: &str) -> Option<(usize, usize)> {
    let Ty::Struct(st) = s else { return None };
    components
        .iter()
        .enumerate()
        .find_map(|(ci, c)| match c.holder {
            Holder::Struct(Ty::Struct(h)) if h.name == st.name => {
                c.func(name).map(|(fi, _)| (ci, fi))
            }
            _ => None,
        })
}

/// The copy `r` asks for, made from the generic function's checked body.
pub fn instantiate(
    components: &[ComponentSig],
    prelude: &crate::prelude::HostPrelude,
    generic: &TypedBody,
    r: &Request,
) -> TypedBody {
    let mut out = generic.clone();
    out.qualified = r.qualified.clone();
    // The parameters given a struct, and the locals that only ever hold one of
    // them (`let t = s`): each is that struct here.
    let mut typed: Vec<(LocalId, Ty)> = Vec::new();
    for &(i, ty) in &r.structs {
        if let Some(&id) = out.params.get(i) {
            typed.push((id, ty));
        }
    }
    let mut assigned = std::collections::BTreeSet::new();
    walk(&out.stmts, &mut |n| {
        if let crate::thir::Node::Stmt(Stmt::Assign {
            place: Place::Local(id),
            ..
        }) = n
        {
            assigned.insert(*id);
        }
        true
    });
    loop {
        let mut more = Vec::new();
        walk(&out.stmts, &mut |n| {
            if let crate::thir::Node::Stmt(Stmt::Let { local, init, .. }) = n
                && let ExprKind::Local(from) = init.kind
                && let Some(&(_, ty)) = typed.iter().find(|(id, _)| *id == from)
                && !assigned.contains(local)
                && !typed.iter().any(|(id, _)| id == local)
                && !more.iter().any(|(id, _)| id == local)
                && matches!(out.locals[local.0 as usize].ty, Ty::Trait(_))
            {
                more.push((*local, ty));
            }
            true
        });
        if more.is_empty() {
            break;
        }
        typed.extend(more);
    }
    for &(id, ty) in &typed {
        out.locals[id.0 as usize].ty = ty;
    }
    visit_mut(&mut out.stmts, &mut |m| {
        let e = match m {
            Mut::Expr(e) => e,
            // A local that holds the struct is given it as itself.
            Mut::Let(local, init) => {
                if typed.iter().any(|(l, _)| *l == local)
                    && let ExprKind::ToTrait { value, .. } = &mut init.kind
                {
                    let value = std::mem::replace(
                        &mut **value,
                        Expr {
                            kind: ExprKind::Error,
                            ty: Ty::Error,
                            range: init.range,
                        },
                    );
                    *init = value;
                }
                return;
            }
            Mut::Range(_) => return,
        };
        match &mut e.kind {
            // Read where a trait value is wanted: the struct, named as the mod
            // declares it (the generic function's own calls dispatch on that name).
            ExprKind::Local(id) => {
                if let Some(&(_, ty)) = typed.iter().find(|(l, _)| l == id)
                    && let Ty::Struct(s) = ty
                {
                    let local = Expr {
                        kind: ExprKind::Local(*id),
                        ty,
                        range: e.range,
                    };
                    e.kind = ExprKind::ToTrait {
                        value: Box::new(local),
                        name: s.name.clone(),
                    };
                }
            }
            // A trait function of a struct: the struct's own function, called
            // directly with the struct as `self`.
            ExprKind::TraitCall {
                thing,
                trait_id,
                method,
                args,
                ..
            } => {
                let ExprKind::ToTrait { value, .. } = &thing.kind else {
                    return;
                };
                let Some(fname) = prelude
                    .traits
                    .get(usize::from(*trait_id))
                    .and_then(|t| t.fns.get(*method))
                    .map(|f| f.name.clone())
                else {
                    return;
                };
                let Some((ci, fi)) = struct_fn(components, value.ty, &fname) else {
                    return;
                };
                let f = &components[ci].fns[fi];
                let mut call_args = vec![(**value).clone()];
                call_args.append(args);
                e.kind = ExprKind::Call {
                    component: ci as u16,
                    func: fi,
                    qualified: f.qualified.clone(),
                    args: call_args,
                    fails: f.fails,
                    waits: None,
                };
            }
            ExprKind::Call { .. } => instantiate_call(components, e),
            _ => {}
        }
    });
    out
}

/// Every copy the bodies' calls ask for, and those the copies' own calls ask for,
/// each made once from its generic function's body (`generic` finds it by component
/// and function).
pub fn all<'b>(
    components: &[ComponentSig],
    prelude: &crate::prelude::HostPrelude,
    bodies: impl IntoIterator<Item = &'b TypedBody>,
    generic: &dyn Fn(u16, usize) -> Option<&'b TypedBody>,
) -> Vec<(Request, TypedBody)> {
    let mut todo: Vec<Request> = Vec::new();
    for b in bodies {
        for r in requests(components, &b.stmts) {
            if !todo.contains(&r) {
                todo.push(r);
            }
        }
    }
    let mut out: Vec<(Request, TypedBody)> = Vec::new();
    while let Some(r) = todo.pop() {
        if out.iter().any(|(d, _)| d.qualified == r.qualified) {
            continue;
        }
        let Some(g) = generic(r.component, r.func) else {
            continue;
        };
        let body = instantiate(components, prelude, g, &r);
        for more in requests(components, &body.stmts) {
            if !out.iter().any(|(d, _)| d.qualified == more.qualified) && !todo.contains(&more) {
                todo.push(more);
            }
        }
        out.push((r, body));
    }
    // In the order of their names: a build's copies come out the same each time.
    out.sort_by(|a, b| a.0.qualified.cmp(&b.0.qualified));
    out
}

/// Whether generic function `(component, func)` is still called as itself (by name)
/// in `bodies`: by a call that has no struct for it, or a `start`.
pub fn called_as_itself<'b>(
    components: &[ComponentSig],
    bodies: impl IntoIterator<Item = &'b TypedBody>,
    component: u16,
    func: usize,
) -> bool {
    let name = &components[usize::from(component)].fns[func].qualified;
    let mut found = false;
    for b in bodies {
        walk(&b.stmts, &mut |n| {
            if let crate::thir::Node::Expr(e) = n {
                match &e.kind {
                    ExprKind::Call { qualified, .. } | ExprKind::Start { qualified, .. }
                        if qualified == name =>
                    {
                        found = true;
                    }
                    _ => {}
                }
            }
            !found
        });
        if found {
            break;
        }
    }
    found
}

/// Whether function `func` of `component` is generic: it takes a trait value, and
/// a call with a struct for each calls a copy.
pub fn is_generic(components: &[ComponentSig], component: u16, func: usize) -> bool {
    !trait_params(components, component, func).is_empty()
}

/// Whether generic function `(component, func)` may be left out of the module
/// when no call names it as itself: it isn't `pub` or `internal` (an entry other
/// entities call), and no hook or trait names it.
fn may_be_left_out(
    components: &[ComponentSig],
    prelude: &crate::prelude::HostPrelude,
    component: u16,
    func: usize,
) -> bool {
    let c = &components[usize::from(component)];
    let f = &c.fns[func];
    let offers = !c.offers.is_empty()
        || match c.holder {
            Holder::Struct(Ty::Struct(s)) => prelude
                .structs
                .iter()
                .any(|p| p.name == s.name && !p.traits.is_empty()),
            _ => false,
        };
    is_generic(components, component, func)
        && !f.public
        && !f.internal
        && f.default_of.is_none()
        && !offers
        && !c
            .hooks
            .iter()
            .any(|h| h.member == crate::brains::HookMember::Fn(func))
}

/// The generic functions reached only through their copies, left out of the module.
/// `bodies` is every body of the mod with the function it is, if any, and the
/// copies (no function): a body left out calls nothing, so a generic function only
/// it calls as itself is left out too.
pub fn left_out(
    components: &[ComponentSig],
    prelude: &crate::prelude::HostPrelude,
    bodies: &[(u16, Option<usize>, &TypedBody)],
) -> Vec<(u16, usize)> {
    let mut out: Vec<(u16, usize)> = bodies
        .iter()
        .filter_map(|&(c, f, _)| Some((c, f?)))
        .filter(|&(c, f)| may_be_left_out(components, prelude, c, f))
        .collect();
    loop {
        let live = || {
            bodies
                .iter()
                .filter(|(c, f, _)| f.is_none_or(|f| !out.contains(&(*c, f))))
                .map(|(_, _, b)| *b)
        };
        let called: Vec<(u16, usize)> = out
            .iter()
            .copied()
            .filter(|&(c, f)| called_as_itself(components, live(), c, f))
            .collect();
        if called.is_empty() {
            return out;
        }
        out.retain(|x| !called.contains(x));
    }
}
