//! `world.spawn(kind, at: place, with: Bug(speed: 2.0))`: a spawn and the first
//! values of the new thing's components [TIER-2 D6; reach].

use patina_sema::Diagnostic;
use patina_sema::dialect::{BodyApi, HostFormCall};
use patina_sema::thir::{Expr, ExprKind};
use patina_sema::ty::Ty;
use patina_syntax::TextRange;
use patina_syntax::ast::{self, ExprKind as AK};

use super::diag;

/// The most vars `with:` gives: one bit each in the call's mask [TIER-2 D6].
pub const SPAWN_WITH_VARS: usize = 64;

/// `world.spawn(kind, at: place, with: Bug(speed: 2.0))`: the spawn, and the new
/// thing's `Bug` from its first tick, each var as `with:` gives it or as `Bug`
/// declares it [TIER-2 D6; reach]; `with: [Bug(…), Glow(…)]` gives several
/// [the owner's decision 7, 2026-12-04]. The call's arguments are the spawn's,
/// then how many components, each one's index and a mask of its vars given (bit
/// `i` for var `i`), then their values, component by component, in the vars'
/// order. Without `with:` it is the spawn as before.
#[inline(never)]
pub(super) fn spawn_form(api: &mut BodyApi<'_>, call: HostFormCall<'_>) -> Expr {
    let HostFormCall {
        receiver,
        member,
        args,
        form,
    } = call;
    let range = form.range;
    let with = args
        .iter()
        .position(|a| a.label().is_some_and(|t| t.text == "with"));
    let rest: Vec<ast::Arg<'_>> = args
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != with)
        .map(|(_, a)| *a)
        .collect();
    let Some(f) = api.host_fn(member, &rest) else {
        if let Some(w) = with.and_then(|i| args[i].value()) {
            api.expr(w, None);
        }
        return Expr::error(range);
    };
    let mut checked = api.args(&f.member().name, f.params(), f.defaults(), &rest, range);
    if let Some(w) = with {
        match spawn_start(api, args[w], range) {
            Some(start) => checked.extend(start),
            None => return Expr::error(range),
        }
    }
    api.host_call(receiver, form, f, checked)
}

/// `with: Bug(speed: 2.0)`, or several components at once, `with: [Bug(speed:
/// 2.0), Glow(level: 3)]`: how many components, each one's index and the mask of
/// its vars given, then the given vars' values, component by component in the
/// list's order [TIER-2 D6; the owner's decision 7, 2026-12-04]; `None` when it
/// is a mistake (reported).
fn spawn_start(api: &mut BodyApi<'_>, arg: ast::Arg<'_>, range: TextRange) -> Option<Vec<Expr>> {
    let at = arg.value().map_or(range, |v| v.range());
    let v = arg.value()?;
    let (elements, listed) = match v.kind() {
        AK::List(items) => (items, true),
        _ => (vec![v], false),
    };
    if elements.is_empty() {
        api.report(diag(|| {
            Diagnostic::error(
                "P0332",
                at,
                "`with:` gives at least one component: `with: [Bug(speed: 2.0), Glow()]`",
            )
            .help("leave `with:` out for a thing with only its prefab's data")
        }));
        return None;
    }
    let mut groups: Vec<(usize, u64, Vec<Expr>)> = Vec::new();
    let mut ok = true;
    for element in elements {
        let Some((ci, mask, values)) = spawn_one(api, element, listed) else {
            ok = false;
            continue;
        };
        if groups.iter().any(|(c, ..)| *c == ci) {
            let name = api.units()[ci].name.clone();
            let at = element.range();
            api.report(diag(|| {
                Diagnostic::error("P0333", at, format!("`with:` gives `{name}` twice"))
                    .help("give each component once, with all the vars it starts with")
            }));
            ok = false;
            continue;
        }
        groups.push((ci, mask, values));
    }
    if !ok {
        return None;
    }
    let int = |n: i64| Expr {
        kind: ExprKind::Int(n),
        ty: Ty::Int,
        range: at,
    };
    let mut out = vec![int(groups.len() as i64)];
    for (ci, mask, _) in &groups {
        out.push(int(*ci as i64));
        out.push(int(*mask as i64));
    }
    out.extend(groups.into_iter().flat_map(|(.., values)| values));
    Some(out)
}

/// One component of `with:`, `Bug(speed: 2.0)`: its index, the mask of the vars
/// given and their values in the vars' order; `None` when it is a mistake
/// (reported). `listed` says it is an item of `with:`'s list.
fn spawn_one(
    api: &mut BodyApi<'_>,
    v: ast::Expr<'_>,
    listed: bool,
) -> Option<(usize, u64, Vec<Expr>)> {
    let at = v.range();
    let shape = |api: &mut BodyApi<'_>| {
        api.report(diag(|| {
            let what = match listed {
                true => "each of `with:`'s items is a component of this mod and the first values of its vars: `with: [Bug(speed: 2.0), Glow()]`",
                false => "`with:` gives a component of this mod and the first values of its vars: `with: Bug(speed: 2.0)`",
            };
            Diagnostic::error("P0332", at, what)
            .help("a var `with:` doesn't name starts as the component declares it; its settings are the prefab's data")
        }));
    };
    let AK::Call {
        callee: Some(callee),
        args: given,
    } = v.kind()
    else {
        api.expr(v, None);
        shape(api);
        return None;
    };
    let ci = match callee.kind() {
        AK::Name(t) => api.units().iter().position(|c| {
            c.name == t.text && c.is_attached() && c.foreign.is_none() && c.client.is_none()
        }),
        _ => None,
    };
    let Some(ci) = ci else {
        api.args_alone(given.as_slice());
        shape(api);
        return None;
    };
    let vars: Vec<(String, Ty)> = api.units()[ci]
        .vars
        .iter()
        .map(|v| (v.name.clone(), v.ty))
        .collect();
    let cname = api.units()[ci].name.clone();
    let mut values: Vec<(usize, Expr)> = Vec::new();
    let mut ok = true;
    for a in &given {
        let Some(value) = a.value() else { continue };
        let label = a.label();
        let found = label.and_then(|t| vars.iter().position(|(n, _)| *n == t.text));
        let Some(i) = found.filter(|i| *i < SPAWN_WITH_VARS) else {
            api.expr(value, None);
            let what = match label {
                Some(t) => format!("`{cname}` has no var `{}`", t.text),
                None => {
                    "each of `with:`'s values is named by its var: `Bug(speed: 2.0)`".to_string()
                }
            };
            let at = label.map_or(value.range(), |t| t.range);
            api.report(diag(|| {
                Diagnostic::error("P0333", at, what)
                    .help("`with:` names vars; a setting is the prefab's data, and a function's value is set on a later tick")
            }));
            ok = false;
            continue;
        };
        if values.iter().any(|(j, _)| *j == i) {
            api.expr(value, None);
            let name = vars[i].0.clone();
            let at = label.map_or(value.range(), |t| t.range);
            api.report(diag(|| {
                Diagnostic::error("P0333", at, format!("`with:` gives `{name}` twice"))
            }));
            ok = false;
            continue;
        }
        let want = vars[i].1;
        let e = api.expr(value, Some(want));
        match api.fit(e, want, &cname, &vars[i].0, value) {
            Some(e) if !e.ty.is_error() => values.push((i, e)),
            _ => ok = false,
        }
    }
    if !ok {
        return None;
    }
    values.sort_by_key(|(i, _)| *i);
    let mask = values.iter().fold(0u64, |m, (i, _)| m | (1u64 << i));
    Some((ci, mask, values.into_iter().map(|(_, e)| e).collect()))
}
