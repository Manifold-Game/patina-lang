//! How often an `on every` timer runs, worked out where it is written [T5].
//!
//! A host runs a timer that doesn't wait on its own schedule: when it is due is the
//! host's. So the host is told how long the interval is, not only how it is written.
//! [`Interval::of`] folds an interval written from literals (`2s`, `4t`), the unit's
//! settings (`let rate = 2/s`) and `*` and `/` (`1 / rate`) into a length of time or a
//! count of the host's ticks, and a data-only host reads it from the unit's
//! description ([`crate::items::HandlerSig::interval`]). The toy runs a timer every
//! whole count of its ticks nearest the interval.

use patina_syntax::SyntaxKind;
use patina_syntax::ast::{self, ExprKind};

use crate::items::{SettingSig, const_number, quantity, ticks_count};
use crate::prelude::HostPrelude;
use crate::ty::Ty;

/// The length of an `on every` timer's interval, as the core works it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Interval {
    /// A time, in seconds, as an `f64`'s bits (`on every 2s`, `on every 1 / rate`).
    Seconds(u64),
    /// A count of the host's ticks, as an `f64`'s bits (`on every 4t` on a host that
    /// declares a unit of ticks).
    Ticks(u64),
}

impl Interval {
    /// How many of a host's ticks the interval is, at `rate` ticks a second: the
    /// whole count nearest it, and at least one.
    pub fn ticks_at(self, rate: u32) -> u32 {
        let n = match self {
            Interval::Seconds(b) => f64::from_bits(b) * f64::from(rate),
            Interval::Ticks(b) => f64::from_bits(b),
        };
        // A cast saturates: a huge interval is as many ticks as a u32 holds.
        (n.round() as u32).max(1)
    }

    /// The interval `e` gives, if it is folded from literals, the unit's settings,
    /// `*` and `/`; `None` for anything else, or an interval of no length.
    pub fn of(
        e: ast::Expr<'_>,
        settings: &[SettingSig],
        prelude: &HostPrelude,
    ) -> Option<Interval> {
        match fold(e, settings, prelude)? {
            Value::Time(s) if s > 0.0 && s.is_finite() => Some(Interval::Seconds(s.to_bits())),
            Value::Ticks(n) if n > 0.0 && n.is_finite() => Some(Interval::Ticks(n.to_bits())),
            _ => None,
        }
    }
}

/// A value an interval is folded from.
#[derive(Clone, Copy)]
enum Value {
    Number(f64),
    /// Seconds.
    Time(f64),
    /// So many a second.
    Rate(f64),
    /// A count of the host's ticks.
    Ticks(f64),
}

fn fold(e: ast::Expr<'_>, settings: &[SettingSig], prelude: &HostPrelude) -> Option<Value> {
    use Value::{Number, Rate, Ticks, Time};
    match e.kind() {
        ExprKind::Paren(Some(inner)) => fold(inner, settings, prelude),
        ExprKind::Literal(t) => match t.kind {
            SyntaxKind::Int | SyntaxKind::Float => t.text.replace('_', "").parse().ok().map(Number),
            _ => match ticks_count(&t.text, prelude) {
                Some(n) => n.replace('_', "").parse().ok().map(Ticks),
                None => match quantity(&t.text)? {
                    (s, Ty::Time) => Some(Time(s)),
                    (r, Ty::Rate) => Some(Rate(r)),
                    _ => None,
                },
            },
        },
        ExprKind::Name(t) => {
            let s = settings.iter().find(|s| s.name == t.text)?;
            let v = const_number(&s.init)?;
            match s.ty {
                Ty::Time => Some(Time(v)),
                Ty::Rate => Some(Rate(v)),
                Ty::Int | Ty::Float => Some(Number(v)),
                _ => None,
            }
        }
        ExprKind::Binary {
            lhs: Some(a),
            op,
            rhs: Some(b),
        } => {
            let (a, b) = (fold(a, settings, prelude)?, fold(b, settings, prelude)?);
            match (op.text.as_str(), a, b) {
                ("*", Number(x), Number(y)) => Some(Number(x * y)),
                ("*", Time(x), Number(y)) | ("*", Number(y), Time(x)) => Some(Time(x * y)),
                ("*", Ticks(x), Number(y)) | ("*", Number(y), Ticks(x)) => Some(Ticks(x * y)),
                ("/", Number(x), Number(y)) => Some(Number(x / y)),
                ("/", Number(x), Rate(y)) => Some(Time(x / y)),
                ("/", Time(x), Number(y)) => Some(Time(x / y)),
                ("/", Ticks(x), Number(y)) => Some(Ticks(x / y)),
                ("+", Time(x), Time(y)) => Some(Time(x + y)),
                ("+", Ticks(x), Ticks(y)) => Some(Ticks(x + y)),
                ("-", Time(x), Time(y)) => Some(Time(x - y)),
                ("-", Ticks(x), Ticks(y)) => Some(Ticks(x - y)),
                _ => None,
            }
        }
        _ => None,
    }
}
