//! One host function called through the canonical ABI: its [`CallPlan`], worked
//! out from the prelude's declaration and the host's WIT when the host is loaded,
//! and the glue function ([`glue`]) a call of it is rewritten into.

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::lower::{fail_flat, flat, flat_result};
use patina_ir::{Callee, Function, Import, Module, Operand, ValTy, runtime};
use patina_sema::prelude::HostMember;
use patina_sema::{HostPrelude, Ty};
use patina_wasm::abi::{CoreSig, Layouts, import_sig};
use wit_parser::{Resolve, Type, TypeDefKind};

use super::shape::{Matcher, Shape, def, wit_name};
use super::values::{lift, load, lower, zero};

/// How a member that `fails` with an enum is answered: as a WIT `result` whose
/// error is that enum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fails {
    /// The error's shape (an [`Shape::Enum`]).
    pub err: Shape,
    /// Where the `ok` and `err` payloads are in the result's memory.
    pub payload: u32,
}

/// What the glue of one host member does: which import it calls, and how each
/// value crosses. Made once per member when the host is loaded ([`plan`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallPlan {
    /// The glue function's name (`patina.call.Store.get`): what a call of the member
    /// is rewritten into.
    pub glue: String,
    /// The import, as the canonical ABI has it.
    pub sig: CoreSig,
    /// Each WIT parameter's shape, the receiver's first when it carries values.
    pub params: Vec<Shape>,
    /// The success's shape; none for a function that gives nothing back.
    pub result: Option<Shape>,
    /// A failing member's error; none for one that can't fail.
    pub fails: Option<Fails>,
    /// Where a refusing member's reason is in the result's memory, after its
    /// case (`"refuses": true`: a WIT `result<T, string>`); none for a member the
    /// host never refuses.
    pub refused_at: Option<u32>,
    /// What a refusal says was refused: the member, by its name.
    pub member: String,
    /// The size and alignment of the result's memory, when the result comes back
    /// through memory.
    pub ret_area: Option<(u32, u32)>,
    /// The values the call is given, as a body passes them.
    pub patina_params: Vec<ValTy>,
    /// The values the call gives back, as a body reads them.
    pub patina_results: Vec<ValTy>,
}

/// The glue function of member `Type.member`.
pub fn glue_name(target: &str) -> String {
    format!("patina.call.{target}")
}

/// The plan for prelude member `member`, which the host calls `func` of interface
/// `iface` (`toy:host/store@0.1.0`, `get`): the shapes its values cross in, or why
/// the generic backend can't call it. A member the host may refuse (`refuses`)
/// answers a `result` whose error is the host's reason.
pub fn plan(
    resolve: &Resolve,
    layouts: &Layouts,
    prelude: &HostPrelude,
    member: &HostMember,
    (iface, func): (&str, &str),
    refuses: bool,
) -> Result<CallPlan, String> {
    let target = member.target.as_deref().unwrap_or(&member.name);
    let wf = patina_wasm::abi::function(resolve, iface, func)?;
    let sig = import_sig(resolve, iface, func)?;
    if sig.indirect_params {
        return Err(format!(
            "`{iface}#{func}` takes more than 16 core values: the generic backend passes \
             parameters flat only"
        ));
    }
    let matcher = Matcher {
        resolve,
        layouts,
        prelude,
    };
    let mut patina_tys: Vec<Ty> = Vec::new();
    if !flat(member.receiver).is_empty() {
        patina_tys.push(member.receiver);
    }
    patina_tys.extend(member.params.iter().map(|p| p.ty));
    if patina_tys.len() != wf.params.len() {
        return Err(format!(
            "`{target}` takes {} values and `{iface}#{func}` {}",
            patina_tys.len(),
            wf.params.len()
        ));
    }
    let params = patina_tys
        .iter()
        .zip(&wf.params)
        .map(|(ty, p)| {
            matcher
                .shape(*ty, &p.ty)
                .map_err(|e| format!("parameter `{}`: {e}", p.name))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let (answer, refused_at) = match refuses {
        true => refusal(
            resolve,
            layouts,
            target,
            (iface, func),
            member.fails,
            wf.result,
        )?,
        false => (wf.result, None),
    };
    let (ok, fails) = match (member.fails, answer) {
        (Some(err_ty), Some(ty)) => {
            let Some(TypeDefKind::Result(r)) = def(resolve, &ty) else {
                return Err(format!(
                    "`{target}` fails, so `{iface}#{func}` must answer with a `result`"
                ));
            };
            if !fail_flat(member.fails).is_empty() {
                return Err(format!(
                    "`{target}` fails with an enum whose cases carry values: the generic \
                     backend lowers plain enums only"
                ));
            }
            let err_wit = r.err.ok_or_else(|| {
                format!("`{iface}#{func}`'s result has no error to answer a failure with")
            })?;
            let err = matcher
                .shape(err_ty, &err_wit)
                .map_err(|e| format!("the error: {e}"))?;
            let payload =
                layouts.payload_offset(wit_parser::Int::U8, [r.ok.as_ref(), r.err.as_ref()]);
            (r.ok, Some(Fails { err, payload }))
        }
        (Some(_), None) => {
            return Err(format!(
                "`{target}` fails, but `{iface}#{func}` answers nothing"
            ));
        }
        (None, ty) => (ty, None),
    };
    let result = match (member.result, ok) {
        (Ty::Unit, None) => None,
        (ty, Some(w)) if ty != Ty::Unit => Some(
            matcher
                .shape(ty, &w)
                .map_err(|e| format!("the result: {e}"))?,
        ),
        (_, w) => {
            return Err(format!(
                "`{target}` and `{iface}#{func}` disagree on whether it gives a value back{}",
                w.map(|w| format!(" (WIT: `{}`)", wit_name(resolve, &w)))
                    .unwrap_or_default()
            ));
        }
    };
    let ret_area = sig.retptr.then(|| {
        let ty: Type = wf.result.expect("a return area holds a result");
        (layouts.size(&ty), layouts.align(&ty))
    });
    let patina_params = patina_tys.iter().flat_map(|t| flat(*t)).collect();
    let patina_results = flat_result(member.result, member.fails);
    Ok(CallPlan {
        glue: glue_name(target),
        sig,
        params,
        result,
        fails,
        refused_at,
        member: target.to_string(),
        ret_area,
        patina_params,
        patina_results,
    })
}

/// A refusing member's WIT answer, `result<T, string>`: its `T` (what the member
/// gives, the plan's to match) and where the reason is in its memory.
fn refusal(
    resolve: &Resolve,
    layouts: &Layouts,
    target: &str,
    (iface, func): (&str, &str),
    fails: Option<Ty>,
    answer: Option<Type>,
) -> Result<(Option<Type>, Option<u32>), String> {
    if fails.is_some() {
        return Err(format!(
            "`{target}` fails and refuses: a member the host may refuse can't fail too"
        ));
    }
    let r = match answer.as_ref().and_then(|t| def(resolve, t)) {
        Some(TypeDefKind::Result(r)) if r.err.is_some_and(|e| is_string(resolve, &e)) => r,
        _ => {
            return Err(format!(
                "`{target}` refuses, so `{iface}#{func}` must answer a `result` whose error                  is a `string`, the host's reason"
            ));
        }
    };
    let at = layouts.payload_offset(wit_parser::Int::U8, [r.ok.as_ref(), r.err.as_ref()]);
    Ok((r.ok, Some(at)))
}

fn is_string(resolve: &Resolve, ty: &Type) -> bool {
    matches!(super::shape::unalias(resolve, ty), Type::String)
}

/// The glue function of `plan`: it takes the member's values as a body passes
/// them, calls the import the canonical ABI's way, and gives back what the body
/// reads. Its import is added to `m`.
pub fn glue(m: &mut Module, plan: &CallPlan) -> Function {
    let import: Import = plan.sig.import();
    if !m
        .imports
        .iter()
        .any(|i| i.module == import.module && i.name == import.name)
    {
        m.imports.push(import);
    }
    let mut b = FnBuilder::new(
        plan.glue.clone(),
        plan.patina_params.clone(),
        plan.patina_results.clone(),
    );
    let mut args = Vec::new();
    let mut at = 0;
    for shape in &plan.params {
        let n = shape.patina_len();
        let vals: Vec<Operand> = (at..at + n).map(|i| l(b.param(i))).collect();
        args.extend(lower(&mut b, m, shape, &vals));
        at += n;
    }
    let area = plan.ret_area.map(|(size, align)| {
        b.call_fn(
            runtime::ALLOC,
            vec![i32c(size as i32), i32c(align as i32)],
            &[ValTy::I32],
        )[0]
    });
    if let Some(a) = area {
        args.push(l(a));
    }
    let results = b.call(
        Callee::Import {
            module: plan.sig.module.clone(),
            name: plan.sig.name.clone(),
        },
        args,
        &plan.sig.results,
    );
    let out = match (area, &plan.fails) {
        (Some(a), Some(f)) => answer_of_result(&mut b, m, plan, f, a),
        (Some(a), None) => {
            let at = match plan.refused_at {
                Some(at) => {
                    fail_if_refused(&mut b, m, &plan.member, a, at);
                    at
                }
                None => 0,
            };
            match &plan.result {
                Some(shape) => load(&mut b, m, shape, &l(a), at),
                None => Vec::new(),
            }
        }
        (None, Some(_)) => unreachable!("a result with an error comes back through memory"),
        (None, None) => match &plan.result {
            Some(shape) => {
                let vals: Vec<Operand> = results.iter().map(|r| l(*r)).collect();
                lift(&mut b, m, shape, &vals)
            }
            None => Vec::new(),
        },
    };
    b.ret(out);
    b.finish()
}

/// A refusing member's answer, `result<T, string>` in memory at `area`: when it is
/// the error, the run fails at the call's statement, saying what was refused and
/// the host's reason (at `at`) ([`crate::entries::FAIL_JOINED`]).
fn fail_if_refused(
    b: &mut FnBuilder,
    m: &mut Module,
    member: &str,
    area: patina_ir::Local,
    at: u32,
) {
    use patina_ir::MemTy;
    let words = patina_ir::refused_words(member);
    let what = m.data(words.as_bytes());
    let refused = b.load(MemTy::U8, l(area), 0);
    b.if_(l(refused), |b| {
        let why = b.load(MemTy::I32, l(area), at);
        let len = b.load(MemTy::I32, l(area), at + 4);
        b.call_fn(
            crate::entries::FAIL_JOINED,
            vec![
                Operand::Data(what),
                i32c(words.len() as i32),
                l(why),
                l(len),
                i32c(0),
                i32c(0),
            ],
            &[],
        );
    });
}

/// A `result<T, E>` in memory at `area` as a failing member's values: its status
/// (-1 for success, else the error's case) and then its success.
fn answer_of_result(
    b: &mut FnBuilder,
    m: &mut Module,
    plan: &CallPlan,
    f: &Fails,
    area: patina_ir::Local,
) -> Vec<Operand> {
    use patina_ir::{Expr, MemTy};
    let disc = b.load(MemTy::U8, l(area), 0);
    let status = b.set(ValTy::I32, Expr::Op(i32c(-1)));
    let ok_tys = plan
        .result
        .as_ref()
        .map(Shape::patina_flat)
        .unwrap_or_default();
    let ok: Vec<patina_ir::Local> = ok_tys
        .iter()
        .map(|t| b.set(*t, Expr::Op(zero(*t))))
        .collect();
    b.if_(l(disc), |b| {
        let e = load(b, m, &f.err, &l(area), f.payload);
        b.assign(status, Expr::Op(e[0].clone()));
    });
    if let Some(shape) = &plan.result {
        let succeeded = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(disc));
        b.if_(l(succeeded), |b| {
            let v = load(b, m, shape, &l(area), f.payload);
            for (t, v) in ok.iter().zip(v) {
                b.assign(*t, Expr::Op(v));
            }
        });
    }
    let mut out = vec![l(status)];
    out.extend(ok.iter().map(|x| l(*x)));
    out
}
