//! What a host's backend can't carry of the language, refused where it is written.
//!
//! The language is every host's, but a backend may not carry all of it. The generic
//! backend that data-only hosts link with keeps no conserved amounts, draws no random
//! numbers and wakes no wait on an event, and a host whose `host.json` names no
//! `guest.tasks` resumes no paused call. A backend says what it can't carry in
//! [`Limits`], which it puts in the prelude it gives the checker
//! ([`crate::HostPrelude::limits`]). The checker then refuses each use where it is
//! written, with a code of its own (P0980 to P0988), so a script its host wouldn't link
//! is told where and why, and never meets the link's refusal (P0990, which is kept for
//! the compiler's own bugs).
//!
//! A backend that carries the whole language (Manifold's) leaves the limits empty, the
//! default. A host program that makes its backend with
//! [`patina_link::generic::GenericBackend`] gets the generic backend's limits filled
//! in; one that checks scripts with an interpreter's front end gives that front end the
//! same limits.
//!
//! How each refusal reads:
//!
//! | Code | Refused | Where |
//! |---|---|---|
//! | P0980 | code that pauses (`wait`, `wait first`, a call of a function that waits) | the `wait` |
//! | P0981 | a wait on an event | the event |
//! | P0982 | `random(…)`, once nothing else is wrong with the call | the call |
//! | P0983 | a conserved amount type | its declaration |
//! | P0984 | a call into another mod, or onto a unit on another carrier | the function's name |
//! | P0985 | a var whose value the backend can't keep between runs (a unique value) | the var |
//! | P0986 | an `upgrade(old)`, once nothing else is wrong with it | the `upgrade` |
//! | P0987 | a persisted var of a type the host doesn't keep | the var |
//! | P0988 | `print(…)` on a host with nowhere to print | the call |

use std::collections::BTreeSet;

use patina_syntax::TextRange;

use crate::diag::Diagnostic;
use crate::items::UnitSig;
use crate::prelude::HostPrelude;
use crate::ty::{Repr, Ty};

/// A part of the language a host's backend can't carry. Each is refused at its
/// source, with its own code (the module docs' table).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lack {
    /// Code that pauses: `wait`, `wait first`, and a call of a function that waits
    /// (P0980). The host resumes no paused call.
    Pausing,
    /// A wait on an event, alone or as an arm of `wait first` (P0981). The host has
    /// no way to say the event came.
    EventWaits,
    /// `random(in:)` and `random(from:)` (P0982). The host draws no numbers.
    Random,
    /// A conserved amount type (P0983). The host keeps no amounts.
    Conserved,
    /// A call into another mod's code, or onto a unit on another carrier (P0984). The
    /// host links one mod's component alone, and runs a unit's code only on its own
    /// carrier.
    RemoteCalls,
    /// A var whose value the backend keeps between runs only if it is plain (P0985):
    /// numbers, quantities, bools, strings, enums, structs, entities, optionals, lists
    /// and maps of these, host handles and the host's points and number layouts. A unique
    /// value is not, alone or held in a list, a map, a struct or an optional.
    KeptVars,
    /// `upgrade(old)` (P0986). The host saves no older copy for one to read.
    Upgrades,
    /// `print(…)` (P0988). The host names nowhere a printed line goes.
    Printing,
}

/// Which persisted vars (a var a persist modifier marks, such as the toy's `saved
/// var`) the host keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Persisted {
    /// Any the language lets a persist modifier mark: the host keeps them its own
    /// way.
    #[default]
    Any,
    /// None: the host names no members to keep them through.
    Nothing,
    /// Only those of this one type (the generic backend's `guest.persist` keeps the
    /// type its load gives an option of).
    Only(Ty),
}

/// What a host's backend can't carry of the language, as its prelude tells the
/// checker. Empty, the default, for a backend that carries all of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    /// What the backend can't carry at all.
    pub lacks: BTreeSet<Lack>,
    /// Which persisted vars it keeps.
    pub persisted: Persisted,
}

impl Limits {
    /// Whether the backend can't carry `lack`.
    pub fn lacks(&self, lack: Lack) -> bool {
        self.lacks.contains(&lack)
    }
}

/// Whether a value of type `ty` is, or holds, a unique value: one the language hands
/// over and never copies ([`Ty::is_unique`]), in a map too.
pub fn holds_unique(ty: Ty) -> bool {
    match ty {
        Ty::Map(kv) => holds_unique(kv.0) || holds_unique(kv.1),
        Ty::Opt(t) | Ty::List(t) => holds_unique(*t),
        Ty::Struct(s) => s.unique || s.fields.iter().any(|(_, t)| holds_unique(*t)),
        Ty::Payload(p) => p
            .cases
            .iter()
            .any(|(_, fields)| fields.iter().any(|(_, t)| holds_unique(*t))),
        t => t.is_unique(),
    }
}

/// Whether a var of type `ty` is kept between runs by a backend that keeps only
/// plain values ([`Lack::KeptVars`]): the generic backend's state codec, whose
/// `patina_link::state::keepable` is this rule. A host's flat layout of whole numbers
/// and floats is kept at the top of a var, slot by slot; points and handles anywhere.
pub fn kept_between_runs(ty: Ty) -> bool {
    kept_flat(ty) || kept_anywhere(ty)
}

/// A host's flat layout that isn't unique and whose slots are 64-bit numbers.
fn kept_flat(ty: Ty) -> bool {
    use patina_host::types::Slot;
    let Ty::Host(h) = ty else { return false };
    h.repr
        .layout()
        .is_some_and(|l| !l.unique && l.slots.iter().all(|s| matches!(s, Slot::I64 | Slot::F64)))
}

/// Whether a value of type `ty` is kept wherever it stands: in a list, a map, a
/// struct's field or an optional too (the generic backend's cell codecs).
pub fn kept_anywhere(ty: Ty) -> bool {
    match ty {
        Ty::Int
        | Ty::Float
        | Ty::Bool
        | Ty::Str
        | Ty::Text
        | Ty::Enum(_)
        | Ty::Moment
        | Ty::Task
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate
        | Ty::Squared(_) => true,
        // An entity, kept as its handle; the backend says what a handle kept from an
        // earlier run is now (`patina.var.entity.found`).
        t if t.is_carrier() => true,
        Ty::Host(h) => h.repr == Repr::Handle || h.repr.is_layout("point"),
        Ty::Struct(s) => !s.unique && s.fields.iter().all(|(_, t)| kept_anywhere(*t)),
        Ty::Payload(p) => p
            .cases
            .iter()
            .all(|(_, fields)| fields.iter().all(|(_, t)| kept_anywhere(*t))),
        Ty::Opt(t) => kept_anywhere(*t),
        Ty::List(t) => kept_anywhere(*t),
        Ty::Map(kv) => kept_anywhere(kv.0) && kept_anywhere(kv.1),
        _ => false,
    }
}

/// The refusal of `lack` at `at`, in a body: what the checker says where code uses
/// what the host can't carry. `what` names the use as written (`random`, `opened`),
/// or the unit an `upgrade` is of. None for a lack refused over the whole mod
/// ([`check_mod`]) or with words of its own ([`remote_refusal`]).
pub fn refusal(lack: Lack, at: TextRange, what: &str) -> Option<Diagnostic> {
    Some(match lack {
        Lack::Pausing => Diagnostic::error(
            "P0980",
            at,
            format!("{what}, and this host can't pause code: it resumes no paused call"),
        )
        .help("do the work at once, or keep a count in a var and act on it in a handler the host runs again"),
        Lack::EventWaits => Diagnostic::error(
            "P0981",
            at,
            format!("this host can't wake a wait on an event: nothing tells it `{what}` came"),
        )
        .help("hear the event in a handler that sets a var, and `wait until` the var"),
        Lack::Random => Diagnostic::error(
            "P0982",
            at,
            "this host draws no random numbers, so `random` can't be called here",
        )
        .help("compute the value from what the script keeps, or ask the host for one through a function it offers"),
        Lack::RemoteCalls => return None,
        Lack::Printing => Diagnostic::error(
            "P0988",
            at,
            format!("`{what}` writes a line to the host's log, and this host keeps none"),
        )
        .help("keep what you would print in a var, or call a function of the host's that shows it"),
        Lack::Upgrades => Diagnostic::error(
            "P0986",
            at,
            format!("this host saves no older copy of `{what}`, so its `upgrade` would never run"),
        )
        .help("leave the upgrade out: a var starts at its starting value"),
        Lack::Conserved | Lack::KeptVars => return None,
    })
}

/// The refusal of a call (`earn`) onto a unit the host can't reach from here
/// ([`Lack::RemoteCalls`]): another mod's (`module`), or one on another carrier
/// (`carrier`, the host's noun for it).
pub fn remote_refusal(
    at: TextRange,
    name: &str,
    module: Option<&str>,
    carrier: &str,
) -> Diagnostic {
    let (message, help) = match module {
        Some(m) => (
            format!(
                "`{name}` is `{m}`'s, and this host doesn't link calls into another mod: it runs each mod's code alone"
            ),
            "do the work in this mod's own code",
        ),
        None => (
            format!(
                "`{name}` runs on another {carrier}'s unit, and this host runs a unit's code only on its own {carrier}"
            ),
            "do the work in the unit's own code, or name a unit on this one with `needs`",
        ),
    };
    Diagnostic::error("P0984", at, message).help(help)
}

/// What only the whole mod's declarations say of `prelude`'s limits: each conserved
/// type (`conserved`: name, where it is declared, its file), each var the host
/// can't keep between runs and each persisted var of a type it doesn't keep. A
/// dependency's units are its own mod's to answer for. Each diagnostic comes with its
/// file's path.
pub fn check_mod(
    prelude: &HostPrelude,
    units: &[UnitSig],
    conserved: &[(String, TextRange, String)],
) -> Vec<(String, Diagnostic)> {
    let limits = &prelude.limits;
    let mut out = Vec::new();
    if limits.lacks(Lack::Conserved) {
        for (name, at, file) in conserved {
            out.push((
                file.clone(),
                Diagnostic::error(
                    "P0983",
                    *at,
                    format!("`{name}` is a conserved type, and this host keeps none"),
                )
                .help("count it in an `int` var, which is copied and added like any number"),
            ));
        }
    }
    let persist_word = prelude
        .surface
        .modifiers
        .iter()
        .find(|(_, m)| m.class == crate::surface::ModifierClass::Persist)
        .map_or("persist", |(w, _)| w.as_str());
    for u in units.iter().filter(|u| u.foreign.is_none()) {
        for v in &u.vars {
            if let Some(d) = var_refusal(limits, persist_word, u, v) {
                out.push((u.file.clone(), d));
            }
        }
    }
    out
}

/// What the host refuses of var `v` of unit `u`: a value it can't keep between runs
/// (P0985), else a persisted var of a type it doesn't keep (P0987).
fn var_refusal(
    limits: &Limits,
    persist_word: &str,
    u: &UnitSig,
    v: &crate::items::VarSig,
) -> Option<Diagnostic> {
    if v.ty.is_error() {
        return None;
    }
    if limits.lacks(Lack::KeptVars) && !kept_between_runs(v.ty) {
        let d = if holds_unique(v.ty) {
            Diagnostic::error(
                "P0985",
                v.name_range,
                format!(
                    "`{}` would keep a unique value (its type is `{}`), and this host can't keep one between runs",
                    v.name, v.ty
                ),
            )
            .help("hold the unique value in a local while a run uses it, and keep its plain fields in the var")
        } else {
            Diagnostic::error(
                "P0985",
                v.name_range,
                format!(
                    "this host can't keep a var of type `{}` between runs: it keeps numbers, quantities, bools, strings, enums, structs, entities, optionals, lists and maps of these, and its handles and points",
                    v.ty
                ),
            )
        };
        return Some(d);
    }
    if !v.persist {
        return None;
    }
    let message = match limits.persisted {
        Persisted::Any => return None,
        Persisted::Only(t) if t == v.ty => return None,
        Persisted::Nothing => format!(
            "`{}.{}` is marked `{persist_word}`, and this host has no store to keep it in",
            u.name, v.name
        ),
        Persisted::Only(t) => format!(
            "`{}.{}` is marked `{persist_word}`, and this host keeps only values of type `{t}`",
            u.name, v.name
        ),
    };
    let help = match limits.persisted {
        Persisted::Only(t) => format!(
            "keep a `{t}` (convert to it when you save, and back when you load), or don't mark the var `{persist_word}`"
        ),
        _ => format!(
            "don't mark the var `{persist_word}`: it is kept while the host runs the script, and starts again after"
        ),
    };
    Some(Diagnostic::error("P0987", v.name_range, message).help(help))
}
