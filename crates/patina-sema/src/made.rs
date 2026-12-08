//! The bodies the core makes of a unit's functions that no script writes: a held
//! call's function ([`crate::FnSig::held`]) and the function that reads or changes a
//! `pub var` for another unit ([`crate::FnSig::getter`]). The build and the
//! interpreter's front end both make them here, so the two run the same code.

use patina_syntax::TextRange;

use crate::items::UnitSig;
use crate::thir::TypedBody;

/// The body of a held call's function ([`crate::FnSig::held`]): the call, on
/// the entity it is given, with the values it is given.
pub fn held(
    ci: usize,
    comp: &UnitSig,
    fi: usize,
    call: &crate::Held,
    units: &[UnitSig],
    prelude: &crate::HostPrelude,
) -> Option<TypedBody> {
    use crate::thir::{BodyKind, Expr, ExprKind, Local, LocalId, Stmt};
    use crate::{Held, Ty};
    let f = &comp.fns[fi];
    let range = TextRange::empty(f.name_range.start);
    let locals: Vec<Local> = f
        .params
        .iter()
        .map(|p| Local {
            name: p.name.clone(),
            ty: p.ty,
            mutable: false,
            range,
        })
        .collect();
    let params: Vec<LocalId> = (0..locals.len() as u32).map(LocalId).collect();
    let local = |i: usize| Expr {
        kind: ExprKind::Local(LocalId(i as u32)),
        ty: f.params[i].ty,
        range,
    };
    let args: Vec<Expr> = (1..f.params.len()).map(local).collect();
    let made = match call {
        Held::Unit { unit, func } => {
            let (target, c) = units
                .iter()
                .enumerate()
                .find(|(_, c)| c.is_attached() && c.name == *unit)?;
            let (func, sig) = c.func(func)?;
            Expr {
                kind: ExprKind::RemoteCall {
                    entity: Box::new(local(0)),
                    unit: target as u16,
                    func,
                    qualified: sig.qualified.clone(),
                    args,
                    fails: None,
                    waits: None,
                },
                ty: Ty::Unit,
                range,
            }
        }
        Held::Host { part, func } => {
            let mut on = local(0);
            if let Some(part) = part {
                let m = prelude.member(prelude.carrier(), part)?;
                on = Expr {
                    kind: ExprKind::HostCall {
                        binding: m.id,
                        receiver: Box::new(on),
                        args: Vec::new(),
                        missing: None,
                    },
                    ty: m.result,
                    range,
                };
            }
            let m = prelude.member(on.ty, func)?;
            // The last parameters it does not hold default to `none`.
            let mut args = args;
            for p in m.params.iter().skip(args.len()) {
                args.push(Expr {
                    kind: ExprKind::None,
                    ty: p.ty,
                    range,
                });
            }
            Expr {
                kind: ExprKind::HostCall {
                    binding: m.id,
                    receiver: Box::new(on),
                    args,
                    missing: m
                        .target
                        .is_none()
                        .then(|| format!("this host has no `{func}`")),
                },
                ty: Ty::Unit,
                range,
            }
        }
    };
    Some(TypedBody {
        qualified: f.qualified.clone(),
        unit: comp.name.clone(),
        unit_index: ci as u16,
        kind: BodyKind::Fn,
        event: String::new(),
        locals,
        params,
        ret: Ty::Unit,
        fails: None,
        stmts: vec![Stmt::Expr(made)],
        range,
        header: range,
    })
}

/// The body of the function that reads a var for another entity's code
/// ([`crate::FnSig::getter`]): it gives the var back.
pub fn getter(ci: usize, comp: &UnitSig, fi: usize, got: crate::Got) -> TypedBody {
    use crate::thir::{BodyKind, ConservedUse, Expr, ExprKind, Local, LocalId, Place, Stmt};
    let f = &comp.fns[fi];
    let range = TextRange::empty(f.name_range.start);
    // The function that changes a `pub var` for another unit of its mod: the
    // var, changed by its one value as an assignment in its own code would [C3].
    if let crate::Got::Set(var, op) = got {
        let ty = f.params.first().map_or(crate::Ty::Error, |p| p.ty);
        return TypedBody {
            qualified: f.qualified.clone(),
            unit: comp.name.clone(),
            unit_index: ci as u16,
            kind: BodyKind::Fn,
            event: String::new(),
            locals: vec![Local {
                name: "value".into(),
                ty,
                mutable: false,
                range,
            }],
            params: vec![LocalId(0)],
            ret: crate::Ty::Unit,
            fails: None,
            stmts: vec![Stmt::Assign {
                place: Place::Var(var),
                op,
                value: Expr {
                    kind: ExprKind::Local(LocalId(0)),
                    ty,
                    range,
                },
                range,
            }],
            range,
            header: range,
        };
    }
    let kind = match got {
        // An amount is read as how much its cell holds [O7].
        crate::Got::Var(i) if matches!(comp.vars[i].ty, crate::Ty::Conserved(_)) => {
            ExprKind::ConservedVar {
                op: ConservedUse::Value,
                var: i,
                name: comp.vars[i].name.clone(),
                args: Vec::new(),
            }
        }
        crate::Got::Var(i) | crate::Got::Set(i, _) => ExprKind::Var(i),
        crate::Got::Setting(i) => ExprKind::Setting(i),
    };
    TypedBody {
        qualified: f.qualified.clone(),
        unit: comp.name.clone(),
        unit_index: ci as u16,
        kind: BodyKind::Fn,
        event: String::new(),
        locals: Vec::new(),
        params: Vec::new(),
        ret: f.ret,
        fails: None,
        stmts: vec![Stmt::Return {
            value: Some(Expr {
                kind,
                ty: f.ret,
                range,
            }),
            range,
        }],
        range,
        header: range,
    }
}
