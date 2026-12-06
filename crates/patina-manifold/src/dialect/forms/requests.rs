//! `requests.send(AuctionHouse.buy, …)`: client code sends one of its mod's requests
//! [A7, P6; items-screens-1].

use patina_sema::Diagnostic;
use patina_sema::dialect::{BodyApi, HostCall, HostFormCall};
use patina_sema::items::Const;
use patina_sema::thir::{Expr, ExprKind};
use patina_sema::ty::Ty;
use patina_syntax::ast::{self, ExprKind as AK};

use super::diag;

/// `requests.send(AuctionHouse.buy, listing: 3, on: house)` in client code
/// [A7, P6; items-screens-1]: the first argument names a request of one of the
/// mod's components, written out (P0862 otherwise, P0863 for no such component,
/// P0864 for no such request); the rest are its handler's values after the
/// sender, by their names and with their defaults, and `on:`, the entity it is
/// about, this component's own when it is left out. A record is not sent from
/// client code (P0865). The call carries the request as `Component.name`.
#[inline(never)]
pub(super) fn request_send(api: &mut BodyApi<'_>, call: HostFormCall<'_>) -> Expr {
    let HostFormCall {
        receiver,
        member,
        args,
        form,
    } = call;
    let range = form.range;
    let first = args
        .first()
        .filter(|a| a.label().is_none())
        .and_then(|a| a.value());
    let named = first.as_ref().and_then(|v| match v.kind() {
        AK::Field {
            base: Some(b),
            name: Some(r),
        } => match b.kind() {
            AK::Name(c) => Some((c.text.clone(), r.text.clone(), v.range())),
            _ => None,
        },
        _ => None,
    });
    let Some((comp, req, at)) = named else {
        let at = first.as_ref().map_or(range, |v| v.range());
        api.report(diag(|| {
            Diagnostic::error(
                "P0862",
                at,
                "`requests.send` names the request first, written out: `requests.send(AuctionHouse.buy, …)`",
            )
        }));
        api.args_alone(args.get(1..).unwrap_or(&[]));
        return Expr::error(range);
    };
    let Some(ci) = api
        .unit_named(&comp)
        .filter(|ci| api.units()[*ci].foreign.is_none())
    else {
        api.report(diag(|| {
            Diagnostic::error(
                "P0863",
                at,
                format!("`{comp}` is not one of this mod's components: client code sends only to its own mod's requests"),
            )
        }));
        api.args_alone(&args[1..]);
        return Expr::error(range);
    };
    let Some(h) = api.units()[ci]
        .handlers
        .iter()
        .find(|h| h.request.as_deref() == Some(req.as_str()))
        .cloned()
    else {
        let have: Vec<String> = api.units()[ci]
            .handlers
            .iter()
            .filter_map(|h| h.request.clone())
            .collect();
        api.report(diag(|| {
            Diagnostic::error("P0864", at, format!("`{comp}` has no request `{req}`")).help(
                match have.is_empty() {
                    true => format!(
                        "`{comp}` handles no request: give it `on request {req}(player: Player, …)`"
                    ),
                    false => format!("its requests: {}", have.join(", ")),
                },
            )
        }));
        api.args_alone(&args[1..]);
        return Expr::error(range);
    };
    // Its values, after the sender.
    let mut params: Vec<(String, Ty)> = Vec::new();
    let mut defaults: Vec<Option<Const>> = Vec::new();
    for p in h.params.iter().skip(1) {
        let inner = match p.ty {
            Ty::Opt(t) => *t,
            t => t,
        };
        if matches!(inner, Ty::Struct(_)) {
            let pn = p.name.clone();
            api.report(diag(|| {
                Diagnostic::error(
                    "P0865",
                    at,
                    format!("`{req}`'s `{pn}` is a record, which client code does not send yet"),
                )
                .help("a screen's button sends a record by its id; from client code send its id as a `string`")
            }));
            api.args_alone(&args[1..]);
            return Expr::error(range);
        }
        params.push((p.label.clone().unwrap_or_else(|| p.name.clone()), p.ty));
        defaults.push(p.default.clone());
    }
    // `on:` is apart from the values: this component's entity when left out.
    let on_arg = args[1..]
        .iter()
        .copied()
        .find(|a| a.label().is_some_and(|t| t.text == "on"));
    let values: Vec<ast::Arg<'_>> = args[1..]
        .iter()
        .copied()
        .filter(|a| a.label().is_none_or(|t| t.text != "on"))
        .collect();
    let mut checked = vec![Expr {
        kind: ExprKind::Str(format!("{comp}.{req}")),
        ty: Ty::Str,
        range: at,
    }];
    checked.extend(api.args(&req, &params, &defaults, &values, range));
    let on = match on_arg {
        Some(a) => api
            .args(
                "send",
                &[("on".to_string(), api.prelude().carrier())],
                &[None],
                &[a],
                range,
            )
            .pop()
            .unwrap_or_else(|| Expr::error(range)),
        None => Expr {
            kind: ExprKind::SelfEntity,
            ty: api.prelude().carrier(),
            range,
        },
    };
    checked.push(on);
    let f = HostCall::bare(member);
    api.host_call(receiver, form, f, checked)
}
