//! `analytics.emit("wave.end", wave: 3)` [TIER-2 A4] and `Loot.roll(table)` [B7;
//! blocks-1b]: two host calls whose arguments are their own.

use patina_sema::Diagnostic;
use patina_sema::dialect::{BodyApi, HostCall, HostFormCall};
use patina_sema::thir::{Expr, ExprKind};
use patina_sema::ty::Ty;

use super::diag;

/// The most characters of an event's name a script writes: the engine's 96, less the
/// mod's id that it puts in front [TIER-2 A4].
pub const ANALYTICS_NAME_CHARS: usize = 64;
/// The most fields an event carries, and characters of a field's key (the engine's).
pub const ANALYTICS_FIELDS: usize = 32;
pub const ANALYTICS_KEY_CHARS: usize = 40;

/// An analytics field's tag for a value of type `t` that is one number: `i` for a
/// whole one (an int, a moment, a time of day), `f` for a decimal (a float, or a unit's
/// number in its base unit) [TIER-2 A4].
fn patina_ir_flat(t: Ty) -> Option<char> {
    match t {
        Ty::Int | Ty::Moment => Some('i'),
        t if t.is_clock() => Some('i'),
        Ty::Float
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate => Some('f'),
        _ => None,
    }
}

/// `analytics.emit("wave.end", wave: 3, won: true)` [TIER-2 A4]: the event's name
/// written out (P0886), then its fields, each labelled with its key (P0887) and a
/// bool, an int, a number (a unit's in its base unit) or a string (P0888). The call
/// carries one string saying all of that (`wave.end,i:wave,b:won`), then the
/// values.
#[inline(never)]
pub(super) fn analytics_emit(api: &mut BodyApi<'_>, call: HostFormCall<'_>) -> Expr {
    let HostFormCall {
        receiver,
        member,
        args,
        form,
    } = call;
    let range = form.range;
    let first = args.first().filter(|a| a.label().is_none());
    let name = first.and_then(|a| a.value()).map(|v| {
        let at = v.range();
        (api.expr(v, Some(Ty::Str)), at)
    });
    let rest = if first.is_some() { &args[1..] } else { args };
    let good_name = |s: &str| {
        !s.is_empty()
            && s.chars().count() <= ANALYTICS_NAME_CHARS
            && s.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-')
            })
    };
    let named = match &name {
        Some((
            Expr {
                kind: ExprKind::Str(s),
                ..
            },
            _,
        )) if good_name(s) => Some(s.clone()),
        _ => None,
    };
    let mut ok = true;
    if named.is_none() {
        let at = name.as_ref().map_or(range, |(_, at)| *at);
        api.report(diag(|| {
            Diagnostic::error(
                "P0886",
                at,
                format!(
                    "an event's name is written out first, of lowercase letters, digits and `_ . -` ({ANALYTICS_NAME_CHARS} at most): `analytics.emit(\"wave.end\", …)`"
                ),
            )
        }));
        ok = false;
    }
    if rest.len() > ANALYTICS_FIELDS {
        let at = rest[ANALYTICS_FIELDS].value().map_or(range, |v| v.range());
        api.report(diag(|| {
            Diagnostic::error(
                "P0887",
                at,
                format!("an event carries {ANALYTICS_FIELDS} fields at most"),
            )
        }));
        ok = false;
    }
    let mut desc = named.unwrap_or_default();
    let mut values = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for a in rest {
        let Some(v) = a.value() else { continue };
        let at = v.range();
        let e = api.expr(v, None);
        let key = a.label().map(|t| t.text.clone());
        let good_key = key.as_deref().is_some_and(|k| {
            !k.is_empty()
                && k.chars().count() <= ANALYTICS_KEY_CHARS
                && k.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        });
        match &key {
            Some(k) if good_key && !seen.contains(k) => seen.push(k.clone()),
            Some(k) if good_key => {
                let k = k.clone();
                api.report(diag(|| {
                    Diagnostic::error("P0887", at, format!("the event has `{k}` twice"))
                }));
                ok = false;
                continue;
            }
            _ => {
                api.report(diag(|| {
                    Diagnostic::error(
                        "P0887",
                        at,
                        format!(
                            "each field of an event is labelled with its key, of lowercase letters, digits and `_` ({ANALYTICS_KEY_CHARS} at most): `analytics.emit(\"wave.end\", wave: 3)`"
                        ),
                    )
                }));
                ok = false;
                continue;
            }
        }
        let tag = match e.ty {
            Ty::Bool => 'b',
            Ty::Str => 's',
            Ty::Error => {
                ok = false;
                continue;
            }
            t => match patina_ir_flat(t) {
                Some(c) => c,
                None => {
                    let shown = t.name(&api.names());
                    api.report(diag(|| {
                        Diagnostic::error(
                            "P0888",
                            at,
                            format!("an event's field is a bool, an int, a number or a string, not a `{shown}`"),
                        )
                        .help("send what the team will count: a record's id, a case's name as a string, a count")
                    }));
                    ok = false;
                    continue;
                }
            },
        };
        desc.push(',');
        desc.push(tag);
        desc.push(':');
        desc.push_str(key.as_deref().unwrap_or_default());
        values.push(e);
    }
    if !ok {
        return Expr::error(range);
    }
    let mut checked = vec![Expr {
        kind: ExprKind::Str(desc),
        ty: Ty::Str,
        range,
    }];
    checked.extend(values);
    let f = HostCall::bare(member);
    api.host_call(receiver, form, f, checked)
}

#[inline(never)]
/// `Loot.roll(table)` [B7; blocks-1b]: the stacks a roll gives, a list of
/// unique values, held where the call is: a `for` loop's list, or kept in a
/// local and handed on from there (the unique pass follows it, A6). The call's
/// place in the mod's code goes with it, so the engine draws two calls apart
/// and a replay draws the same.
pub(super) fn loot_roll(api: &mut BodyApi<'_>, call: HostFormCall<'_>) -> Expr {
    let HostFormCall {
        receiver,
        member,
        args,
        form,
    } = call;
    let range = form.range;
    let Some(f) = api.host_fn(member, args) else {
        return Expr::error(range);
    };
    let mut checked = api.args(&f.member().name, f.params(), f.defaults(), args, range);
    checked.push(Expr {
        kind: ExprKind::Str(format!("{}@{}", api.unit().name, range.start)),
        ty: Ty::Str,
        range,
    });
    api.host_call(receiver, form, f, checked)
}
