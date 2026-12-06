//! What the compiler makes for the hooks a brain file names [H2]: a getter for a
//! setting or a `var` named as a target, and a function that calls a world
//! component's function on the world's carrier.

use patina_sema::brains::HookMember;
use patina_sema::items::ComponentSig;
use patina_sema::prelude::HostPrelude;
use patina_sema::ty::Ty;
use patina_syntax::TextRange;

// ---- What the compiler makes for a hook --------------------------------------------

/// The functions the compiler makes for the targets a brain names that are a
/// setting or a `var` [H2, 1.4]: `Script("nest")` answers the setting's value, read
/// when the brain asks. Each is component `ci`'s, named as a function of it would be
/// (`Magpie.nest`: a component's members have one name each), takes nothing, and
/// gives the member's value.
///
/// And for a world component's function a brain names (`world.Seasons.grazing_factor`)
/// [H2]: a function that calls it on the world's carrier, as
/// `world.Seasons.grazing_factor()` in a score would, handing on the brain's entity
/// when it takes one. It is named as the brain file writes it, a name no function of
/// a component can have, and kept with the world component.
///
/// And for each `Script` the mod's data names in a dependency's struct
/// ([`HostPrelude::scripts_offered`]): the same function, which the mod offers for
/// the dependency's call through the engine (`calls.call-script`) [Q1; the owner's
/// decision, 2026-12-05].
pub fn target_getters(
    prelude: &HostPrelude,
    components: &[ComponentSig],
) -> Vec<(usize, patina_sema::thir::TypedBody)> {
    use patina_sema::thir::{BodyKind, Expr, ExprKind, Local, LocalId, Stmt, TypedBody};
    let mut out = Vec::new();
    for (ci, c) in components.iter().enumerate() {
        let mut made: Vec<String> = Vec::new();
        for h in &c.hooks {
            let at = c.name_range;
            let body = |qualified: String, locals, params, ty, kind| TypedBody {
                qualified,
                component: c.name.clone(),
                component_index: ci as u16,
                kind: BodyKind::Fn,
                event: String::new(),
                locals,
                params,
                ret: ty,
                fails: None,
                stmts: vec![Stmt::Return {
                    value: Some(Expr {
                        kind,
                        ty,
                        range: at,
                    }),
                    range: at,
                }],
                range: at,
                header: at,
            };
            if h.world {
                let HookMember::Fn(fi) = h.member else {
                    continue;
                };
                let qualified = world_hook_name(&c.name, &c.fns[fi].name);
                if made.contains(&qualified) {
                    continue;
                }
                let Some(call) = world_call(prelude, c, ci, fi, at) else {
                    continue;
                };
                made.push(qualified.clone());
                let f = &c.fns[fi];
                let locals: Vec<Local> = f
                    .params
                    .iter()
                    .map(|p| Local {
                        name: p.name.clone(),
                        ty: p.ty,
                        mutable: false,
                        range: at,
                    })
                    .collect();
                let params = (0..locals.len() as u32).map(LocalId).collect();
                out.push((ci, body(qualified, locals, params, f.ret, call)));
                continue;
            }
            let (name, ty, kind) = match h.member {
                HookMember::Setting(si) => {
                    let s = &c.settings[si];
                    (s.name.as_str(), s.ty, ExprKind::Setting(si))
                }
                HookMember::Var(vi) => {
                    let v = &c.vars[vi];
                    (v.name.as_str(), v.ty, ExprKind::Var(vi))
                }
                HookMember::Fn(_) => continue,
            };
            let qualified = format!("{}.{name}", c.name);
            if made.contains(&qualified) {
                continue;
            }
            made.push(qualified.clone());
            out.push((ci, body(qualified, Vec::new(), Vec::new(), ty, kind)));
        }
        for (_, sci, fi) in patina_sema::data::script_targets(&prelude.scripts_offered, components)
        {
            if sci != ci {
                continue;
            }
            let at = c.name_range;
            let qualified = world_hook_name(&c.name, &c.fns[fi].name);
            if made.contains(&qualified) {
                continue;
            }
            let Some(call) = world_call(prelude, c, ci, fi, at) else {
                continue;
            };
            made.push(qualified.clone());
            let f = &c.fns[fi];
            let locals: Vec<Local> = f
                .params
                .iter()
                .map(|p| Local {
                    name: p.name.clone(),
                    ty: p.ty,
                    mutable: false,
                    range: at,
                })
                .collect();
            let params = (0..locals.len() as u32).map(LocalId).collect();
            out.push((
                ci,
                TypedBody {
                    qualified,
                    component: c.name.clone(),
                    component_index: ci as u16,
                    kind: BodyKind::Fn,
                    event: String::new(),
                    locals,
                    params,
                    ret: f.ret,
                    fails: None,
                    stmts: vec![Stmt::Return {
                        value: Some(Expr {
                            kind: call,
                            ty: f.ret,
                            range: at,
                        }),
                        range: at,
                    }],
                    range: at,
                    header: at,
                },
            ));
        }
    }
    out
}

/// The name of the function the compiler makes for a world component's function a
/// brain names: `world.Seasons.grazing_factor`, as the brain file writes it [H2].
pub fn world_hook_name(component: &str, function: &str) -> String {
    format!("world.{component}.{function}")
}

/// `world.<c>.<fi>(…)` with the made function's parameters, as code writes it: the
/// component on the world's carrier (`world.carrier`), called as any component's
/// function on another entity is. None on a host whose world has no carrier.
fn world_call(
    prelude: &HostPrelude,
    c: &ComponentSig,
    ci: usize,
    fi: usize,
    at: TextRange,
) -> Option<patina_sema::thir::ExprKind> {
    use patina_sema::thir::{Expr, ExprKind, LocalId};
    let world = prelude.global("world")?;
    let carrier = prelude.member(world.result, "carrier")?;
    let world = Expr {
        kind: ExprKind::HostCall {
            binding: world.id,
            receiver: Box::new(Expr {
                kind: ExprKind::Error,
                ty: Ty::Unit,
                range: at,
            }),
            args: Vec::new(),
            missing: None,
        },
        ty: world.result,
        range: at,
    };
    let on = Expr {
        kind: ExprKind::HostCall {
            binding: carrier.id,
            receiver: Box::new(world),
            args: Vec::new(),
            missing: None,
        },
        ty: Ty::Entity,
        range: at,
    };
    let f = &c.fns[fi];
    let args = f
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| Expr {
            kind: ExprKind::Local(LocalId(i as u32)),
            ty: p.ty,
            range: at,
        })
        .collect();
    Some(ExprKind::RemoteCall {
        entity: Box::new(on),
        component: ci as u16,
        func: fi,
        qualified: f.qualified.clone(),
        args,
        fails: f.fails,
        waits: None,
    })
}
