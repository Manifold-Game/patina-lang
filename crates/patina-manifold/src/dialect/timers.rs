//! Manifold's timers [T5, B4]: the run the host wraps an `on every`, `on tick` or
//! `on start` handler's code in. The engine keeps when each timer runs next and
//! hands a mod its due timers; the mod runs each and answers how long until the next
//! (`Entity.timer_runs`, `Entity.timer_starts`). A block's timer is the engine's
//! alone, set when the mod loads: its interval is only checked.
//!
//! Called from [`super::ManifoldDialect`]'s `finish_body`, on the code of a timer
//! (the function an `on every` handler's code is checked as).

use patina_sema::Diagnostic;
use patina_sema::dialect::BodyApi;
use patina_sema::items::Const;
use patina_sema::kinds::KindClass;
use patina_sema::thir::{Expr, ExprKind, Stmt};
use patina_sema::ty::Ty;
use patina_syntax::ast::{self, ExprKind as AK};

/// An `on every` timer's function [T5], around the handler's code `body`. The
/// engine keeps when each timer runs next and hands a mod its due timers; the
/// mod runs this for each and tells the engine how long until the next run.
/// So: the interval, read once and first, with the component's settings and
/// vars in reach; and the code, when the host says it runs. It does not for an
/// interval that is no time above zero, nor for a timer the engine is only
/// starting. The interval read is the one the engine is answered after the
/// code: code that changes its own interval is felt at the next run.
pub fn run(api: &mut BodyApi<'_>, h: ast::Handler<'_>, body: Vec<Stmt>) -> Vec<Stmt> {
    if api.unit().is(KindClass::PerHandle) {
        block_timer(api, h);
        return body;
    }
    let Some(written) = h.interval() else {
        if let [word] = h.event().as_slice()
            && word.text == "start"
        {
            return start_run(api, h, body);
        }
        return tick_run(api, h, body);
    };
    let range = written.range();
    let text = patina_sema::items::site_words(written.0);
    let x = api.expr(written, None);
    let interval = if x.ty == Ty::Time || x.ty.is_error() {
        x
    } else if x.ty == Ty::Rate {
        // Designed (examples/scripts/04-tower-defense/mistakes/t1): a rate is how
        // often, and `every` takes how long between.
        let fixed = match written.kind() {
            AK::Name(_) | AK::Field { .. } | AK::Literal(_) | AK::Paren(_) => {
                format!("1 / {text}")
            }
            _ => format!("1 / ({text})"),
        };
        // With a setting's own default, what that comes to.
        let example = api.blame_setting(&x).and_then(|i| {
            let s = &api.unit().settings[i];
            match s.init {
                Const::Float(bits) if f64::from_bits(bits) > 0.0 => Some(format!(
                    " With {}, that's every {}s.",
                    s.init_text,
                    seconds(1.0 / f64::from_bits(bits))
                )),
                _ => None,
            }
        });
        api.report({
            Diagnostic::error(
                "P0510",
                range,
                format!("`every` takes a time, but `{text}` is a rate (per second)."),
            )
            .help(format!(
                "The time between runs is one over the rate: `every {fixed}`.{}",
                example.unwrap_or_default()
            ))
            .fix(format!("Use {fixed}"), range, fixed.clone())
        });
        Expr::error(range)
    } else {
        let what = x.ty.a_named(&api.names());
        api.report({
            Diagnostic::error(
                "P0510",
                range,
                format!("`every` takes a time, but this is {what}."),
            )
            .help("say how long between runs: `on every 0.5s`")
        });
        Expr::error(range)
    };
    let Some(runs) = api.prelude().member(api.prelude().carrier(), "timer_runs") else {
        // A host with no timers: the code is checked, and never run.
        return body;
    };
    let missing = runs
        .target
        .is_none()
        .then(|| "this host has no timers".to_string());
    // The statement is the interval's: a line of the function's own, where the
    // interval is read and a failure reading it is said.
    vec![Stmt::If {
        cond: Expr {
            kind: ExprKind::HostCall {
                binding: runs.id,
                receiver: Box::new(Expr {
                    kind: ExprKind::SelfEntity,
                    ty: api.prelude().carrier(),
                    range,
                }),
                args: vec![interval],
                missing,
            },
            ty: Ty::Bool,
            range,
        },
        then: body,
        otherwise: Vec::new(),
        range,
    }]
}

/// `on tick`'s run [T5; dec:803]: a timer whose interval is the shortest the
/// engine keeps, one tick (any time above zero shorter than a tick comes to one).
fn tick_run(api: &mut BodyApi<'_>, h: ast::Handler<'_>, body: Vec<Stmt>) -> Vec<Stmt> {
    let range = h.event_range();
    let Some(runs) = api.prelude().member(api.prelude().carrier(), "timer_runs") else {
        return body;
    };
    let missing = runs
        .target
        .is_none()
        .then(|| "this host has no timers".to_string());
    vec![Stmt::If {
        cond: Expr {
            kind: ExprKind::HostCall {
                binding: runs.id,
                receiver: Box::new(Expr {
                    kind: ExprKind::SelfEntity,
                    ty: api.prelude().carrier(),
                    range,
                }),
                args: vec![Expr {
                    kind: ExprKind::Float(1e-9f64.to_bits()),
                    ty: Ty::Time,
                    range,
                }],
                missing,
            },
            ty: Ty::Bool,
            range,
        },
        then: body,
        otherwise: Vec::new(),
        range,
    }]
}

/// `on start`'s run [D5]: its timer's code runs on the engine's starting row
/// alone, and the timer then waits longer than any world lasts.
fn start_run(api: &mut BodyApi<'_>, h: ast::Handler<'_>, body: Vec<Stmt>) -> Vec<Stmt> {
    let range = h.event_range();
    let Some(starts) = api
        .prelude()
        .member(api.prelude().carrier(), "timer_starts")
    else {
        return body;
    };
    let missing = starts
        .target
        .is_none()
        .then(|| "this host has no timers".to_string());
    vec![Stmt::If {
        cond: Expr {
            kind: ExprKind::HostCall {
                binding: starts.id,
                receiver: Box::new(Expr {
                    kind: ExprKind::SelfEntity,
                    ty: api.prelude().carrier(),
                    range,
                }),
                args: Vec::new(),
                missing,
            },
            ty: Ty::Bool,
            range,
        },
        then: body,
        otherwise: Vec::new(),
        range,
    }]
}

/// A block's `on every` [B4]: the engine's, set when the mod loads, so how
/// often (and the chance) may use only the block's settings and numbers. Its
/// code runs whenever the engine says: nothing reads the interval at a run.
fn block_timer(api: &mut BodyApi<'_>, h: ast::Handler<'_>) {
    let Some(written) = h.interval() else {
        return;
    };
    // `on every 6min..10min`: a wait drawn between two times.
    let parts: Vec<ast::Expr<'_>> = match written.kind() {
        AK::Binary {
            lhs: Some(l),
            op,
            rhs: Some(r),
        } if op.text == ".."
            && h.every_random().is_none()
            && api.prelude().words().chance(h).is_none() =>
        {
            vec![l, r]
        }
        _ => vec![written],
    };
    for x in parts {
        let e = api.expr_ticks(x, Some(Ty::Time));
        if !e.ty.is_error() && e.ty != Ty::Time {
            let what = e.ty.a_named(&api.names());
            let at = x.range();
            api.report({
                Diagnostic::error(
                    "P0510",
                    at,
                    format!("`every` takes a time, but this is {what}."),
                )
                .help("say how long between runs: `on every ~8min`")
            });
        }
    }
    // A name that is no setting (P0471) and a chance outside 0 to 1 (P0470) leave
    // the timer with no form, and are said where the item is read
    // ([`crate::blocks::timer_refused`]). Said here: a chance whose value is in
    // range but isn't a float.
    let words = api.prelude().words();
    let formed = patina_sema::blocks::timer_form(h, words, api.unit()).is_some();
    if let Some(c) = words.chance(h) {
        let e = api.expr(c, Some(Ty::Float));
        if formed && !e.ty.is_error() && e.ty != Ty::Float {
            let at = c.range();
            api.report({
                Diagnostic::error(
                    "P0470",
                    at,
                    "a chance is a number from 0 to 1: `chance: 0.05` is one roll in twenty",
                )
            });
        }
    }
}

/// A number of seconds as a message writes it: `0.5`, `2`, `0.333`.
fn seconds(s: f64) -> String {
    let text = format!("{s:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text.is_empty() {
        "0".into()
    } else {
        text.into()
    }
}
