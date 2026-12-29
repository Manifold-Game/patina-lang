//! What a host's backend can't carry of the language, refused where it is written.
//!
//! The language is every host's, but a backend may not carry all of it. The generic
//! backend that data-only hosts link with keeps no conserved amounts without a ledger
//! (`guest.ledger`), draws no random numbers without a draw (`guest.random`), and
//! resumes no paused call without `guest.tasks`. A backend says what it can't carry in
//! [`Limits`], which it puts in the prelude it gives the checker
//! ([`crate::HostPrelude::limits`]). The checker then refuses each use where it is
//! written, with a code of its own (P0980 to P0989), so a script its host wouldn't link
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
//! | P0981 | a wait on an event, on another carrier's event, or on another mod's | the event |
//! | P0982 | `random(…)`, once nothing else is wrong with the call | the call |
//! | P0983 | a conserved amount type, on a host that keeps no ledger | its declaration |
//! | P0984 | a call into another mod | the function's name |
//! | P0984 | a unit on another carrier: a call or var of it, or asking whether a carrier has it (`?`, `with`) | the call's name, or what asks |
//! | P0984 | a call onto another carrier's unit whose code starts a task or emits, on a host that runs it inside the caller's run | the call's name |
//! | P0984 | `if mod`, on a host that doesn't say which mods are loaded | the mod's name |
//! | P0984 | a handler of an event a unit raises, the mod's own or another mod's, on a host that carries none back to a handler | the event |
//! | P0984 | a struct that leaves a dependency's trait's function to its default, on a host that carries no struct to another mod (the generic backend's without `guest.mods.call-struct`) | the struct's name |
//! | P0985 | a var whose value the backend can't keep between runs (a unique value, without a ledger) | the var |
//! | P0986 | an `upgrade(old)`, once nothing else is wrong with it | the `upgrade` |
//! | P0987 | a persisted var of a type the host doesn't keep | the var |
//! | P0988 | `print(…)` on a host with nowhere to print | the call |
//! | P0989 | finding every carrier of a unit (`world.all`, `world.count`), or finding by distance (`within:`, `nearby`) | the find |
//! | P0989 | finding what offers a trait (`world.all(Opens)`, `other.Opens?`), on a host that lists no offers, or by distance | the find |

use std::collections::BTreeSet;

use patina_syntax::TextRange;

use crate::diag::Diagnostic;
use crate::items::UnitSig;
use crate::prelude::HostPrelude;
use crate::surface::a;
use crate::thir::{ExprKind, Node, QueryOf, Stmt, walk};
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
    /// A wait on an event of a unit on another carrier (`wait foe.Health.died`),
    /// alone or as an arm of `wait first` (P0981). The host wakes a paused call on
    /// its own carrier's events and the events it fires, and carries no event from
    /// another carrier's run to it. A host of instances that carries answers between
    /// runs (the generic backend's `guest.tasks.signals`) does: the raising
    /// carrier's run sends the event on.
    CarrierEventWaits,
    /// A call onto another carrier's unit of a function that waits (P0980): the
    /// host runs such a call inside the caller's run, on the other carrier's copy,
    /// and has nowhere to keep it paused ([`remote_wait_refusal`]). A host of
    /// instances that routes calls and carries answers between runs runs it as a
    /// run of its own on that carrier, whose task answers the caller's paused call.
    CarrierCallWaits,
    /// A call onto another carrier's unit of a function whose code, or what it
    /// calls, starts a task or emits (P0984): the host runs such a call inside the
    /// caller's run, so the task would be the caller's and the event heard on the
    /// caller's carrier ([`carrier_effect_refusal`]). A host of instances that routes
    /// calls (the generic backend's `guest.mods.call`) runs it as a run of its own on
    /// that carrier.
    CarrierCallEffects,
    /// A wait for another mod's event (`wait belt.carried`, `wait d.Door.opened` of
    /// a dependency's unit), alone or as an arm of `wait first` (P0981), on a
    /// backend that builds one ([`Limits::mod_event_waits`]): the host carries no
    /// event from the raising mod's run to the waiting call. One that carries events
    /// between mods and answers between runs (the generic backend's
    /// `guest.mods.raise` and `guest.tasks.signals`) does: the raising run sends
    /// the event on, and the waiting call listens for it.
    ModEventWaits,
    /// A call into another mod of a function that waits (P0980): the callee's
    /// paused call answers later, in a run of its own, and the host carries no
    /// answer from that run to the caller's paused call (the generic backend's
    /// `guest.tasks.signals`; [`remote_wait_refusal`]).
    ModCallWaits,
    /// `random(in:)` and `random(from:)` (P0982). The host draws no numbers.
    Random,
    /// A conserved amount type (P0983). The host keeps no ledger to keep amounts in
    /// (the generic backend's `guest.ledger`).
    Conserved,
    /// A call into another mod's code (P0984). The host links one mod's component
    /// alone.
    ModCalls,
    /// A unit on another carrier (P0984): a call of its function or a read or write
    /// of its `pub var`, and asking whether a carrier has it (`other.Health?`, `with
    /// Health`). The host keeps one copy of each unit, so its code runs only on its
    /// own carrier. A host that keeps a copy for each carrier (the generic backend's
    /// `guest.instances`) carries it.
    OtherCarriers,
    /// Finding every carrier of a unit (P0989): `world.all(Unit)`, `world.count`.
    /// The host names no list of the carriers (the generic backend's
    /// `guest.find.all`).
    Finding,
    /// Finding a unit's carriers by distance (P0989): `world.all(Unit, within:,
    /// of:)`, `nearby`. The host knows no carrier's place (the generic backend's
    /// `guest.find.near`).
    FindingNear,
    /// Finding what offers a trait by distance (P0989): `world.all(Opens, within:,
    /// of:)`, `nearby(Opens, …)`. The host lists offers, not where they are.
    TraitsNear,
    /// A var whose value the backend keeps between runs only if it is plain (P0985):
    /// numbers, quantities, bools, strings, enums, structs, entities, optionals, lists
    /// and maps of these, host handles and the host's points and number layouts, and,
    /// on a host that keeps a ledger, the unique values [`kept_between_runs`] names.
    KeptVars,
    /// A var that keeps a unique value between runs (P0985): an amount or a unique
    /// struct, alone or in a list, a map, a struct or an optional. The host keeps no
    /// ledger (the generic backend's `guest.ledger`), which is where an amount's
    /// count is kept, outside the module's bytes.
    KeptUnique,
    /// `upgrade(old)` (P0986). The host saves no older copy for one to read.
    Upgrades,
    /// `print(…)` (P0988). The host names nowhere a printed line goes.
    Printing,
    /// `if mod name { … }` (P0984). The host doesn't say which mods are loaded (the
    /// generic backend's `guest.mods.loaded`).
    ModsLoaded,
    /// Finding what offers a trait (P0989): `world.all(Opens)`, `other.Opens?`. The
    /// host lists no mod's offers (the generic backend's `guest.mods.things`).
    FindingByTrait,
    /// Hearing an event a unit raises (P0984), the mod's own (`on opened`, `on
    /// door.opened`) or a dependency's (`on vault.paid(…)`), and one the host fires.
    /// A handler runs in a run of its own after the run that raised its event, which
    /// the host starts (the generic backend's `guest.mods.raise` and `hear`).
    Events,
    /// A struct of the mod's that offers a dependency's trait and leaves one of its
    /// functions to the trait's default (P0984): the default runs in the trait's mod
    /// ([`crate::defaults`]), and the host carries no struct's value to another mod
    /// as the receiver (the generic backend's, on a host without
    /// `guest.mods.call-struct`).
    StructDefaults,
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
    /// Those whose values a store keeps ([`kept_in_store`]): the generic backend's
    /// `guest.persist` keeps each as bytes, between the host's own runs.
    Values,
}

/// Whether a persisted var of type `ty` is kept in a store that outlives the host's
/// runs ([`Persisted::Values`]): a value that means the same when the host starts
/// again. Numbers, quantities, bools, strings and enums, a host's flat values of
/// numbers (a place), and structs, optionals, lists and maps of these. Not what
/// stands for something only while the host runs (an entity, a thing, a host's
/// handle, a task, a moment on its clock), nor a function or a trait value. On a host
/// that keeps a ledger (`ledger`), a unique value too, where it is kept between runs
/// ([`kept_between_runs`]): its amounts are in their cells, and the rest is plain.
pub fn kept_in_store(ty: Ty, ledger: bool) -> bool {
    let kept_in_store = |t: Ty| kept_in_store(t, ledger);
    if kept_flat(ty) {
        return true;
    }
    match ty {
        Ty::Int
        | Ty::Float
        | Ty::Bool
        | Ty::Str
        | Ty::Text
        | Ty::Enum(_)
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate
        | Ty::Squared(_) => true,
        t if t.is_carrier() => false,
        Ty::Host(_) => ty.is_float_vector(),
        Ty::Conserved(_) => ledger,
        Ty::Struct(s) => (ledger || !s.unique) && s.fields.iter().all(|(_, t)| kept_in_store(*t)),
        Ty::Payload(p) => p
            .cases
            .iter()
            .all(|(_, fields)| fields.iter().all(|(_, t)| kept_in_store(*t))),
        Ty::Opt(t) | Ty::List(t) => kept_in_store(*t),
        Ty::Map(kv) => kept_in_store(kv.0) && kept_in_store(kv.1),
        _ => false,
    }
}

/// Whether a var of type `ty` is persisted without a modifier to say so, on a host
/// whose limits are `limits`: a map whose values keep amounts, where the host's store
/// keeps the vars a modifier marks ([`Persisted::Values`]). The amounts are in the
/// host's ledger, each in the cell of its entry's key (`Bank.boxes/7`), and the ledger
/// outlives a release: without its keys, what they hold would be in no var's hands.
pub fn kept_with_conserved(limits: &Limits, ty: Ty) -> bool {
    fn holds_conserved(ty: Ty) -> bool {
        match ty {
            Ty::Conserved(_) => true,
            Ty::Struct(s) => s.fields.iter().any(|(_, t)| holds_conserved(*t)),
            _ => false,
        }
    }
    limits.persisted == Persisted::Values
        && !limits.lacks(Lack::KeptUnique)
        && matches!(ty, Ty::Map(kv) if holds_conserved(kv.1))
        && kept_between_runs(ty, true)
        && kept_in_store(ty, true)
}

/// Whether nothing of unit `unit` outlives a release on a host whose limits are
/// `limits`: the host keeps only the vars a persist modifier marks
/// ([`Persisted::Values`], or none at all), and the unit marks none. Its `upgrade`
/// would never run (P0986).
pub fn keeps_nothing(limits: &Limits, unit: &crate::UnitSig) -> bool {
    !matches!(limits.persisted, Persisted::Any) && !unit.vars.iter().any(|v| v.persist)
}

/// What a host's backend can't carry of the language, as its prelude tells the
/// checker. Empty, the default, for a backend that carries all of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    /// What the backend can't carry at all.
    pub lacks: BTreeSet<Lack>,
    /// Which persisted vars it keeps.
    pub persisted: Persisted,
    /// Whether, and how, the backend builds a wait for another mod's event (`wait
    /// belt.carried`, `wait d.Door.opened` of a dependency's unit). The event must
    /// be carried from the raising mod's run to the waiting call, so a backend
    /// builds one only by saying how ([`ModEventWaits`]); the default refuses every
    /// such wait as not built (P0820).
    pub mod_event_waits: ModEventWaits,
}

/// How a backend builds a wait for another mod's event ([`Limits::mod_event_waits`]):
/// who carries the event from the raising mod's run to the waiting call, which
/// settles the name the wait listens for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModEventWaits {
    /// It doesn't: every such wait is refused as not built (P0820).
    #[default]
    NotBuilt,
    /// The backend carries the event: the raising mod's run sends each event it
    /// tells other mods on, under the event's name across mods
    /// ([`crate::items::mod_event_name`], `belts::Belt.carried`), and the wait
    /// listens for that name. The generic backend; where its host can't carry the
    /// send, the wait is [`Lack::ModEventWaits`].
    Sent,
    /// The host carries the event: it wakes a dependent's paused call on a
    /// dependency's `pub` event itself, as it hands the raise to the dependent's
    /// handlers, so the wait names the raise as the raising mod keys it
    /// ([`crate::items::raise_name_in`], `belts:belt.carried`). A host whose task
    /// system wakes a paused call on another mod's raise, as Manifold's engine does
    /// (`tasks.pause-on`).
    Raised,
}

impl ModEventWaits {
    /// Whether the backend builds the wait at all.
    pub fn built(self) -> bool {
        self != Self::NotBuilt
    }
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
///
/// On a host that keeps a ledger (`ledger`; [`Lack::KeptUnique`] lifted), unique
/// values are kept too, where the lowering gives their amounts a cell: an amount as
/// a var's own value (its cell is the var's, `Bank.vault`), and a map's values,
/// whose amounts are each in the entry's cell (`Bank.boxes/7`). A unique struct's
/// plain fields are kept as a struct's are, wherever a struct is: only the checker
/// conserves a unique struct of plain values, so it needs no cell. An amount
/// anywhere else (in a list, an optional, a struct the var holds itself) has no
/// cell, and isn't kept.
pub fn kept_between_runs(ty: Ty, ledger: bool) -> bool {
    if kept_flat(ty) {
        return true;
    }
    match ty {
        _ if !ledger => kept_anywhere(ty),
        Ty::Conserved(_) => true,
        Ty::Map(kv) => kept_where(kv.0, true) && kept_in_row(kv.1),
        t => kept_where(t, true),
    }
}

/// Whether a map's value of type `ty` is kept on a host with a ledger: an amount in
/// it is in the entry's cell, and the rest is kept as [`kept_where`] keeps it.
fn kept_in_row(ty: Ty) -> bool {
    match ty {
        Ty::Conserved(_) => true,
        Ty::Struct(s) => s.fields.iter().all(|(_, t)| kept_in_row(*t)),
        t => kept_where(t, true),
    }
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
    kept_where(ty, false)
}

/// [`kept_anywhere`], a unique struct of plain values kept too when `sole`: its
/// fields are bytes like any struct's, and the checker keeps it from being copied.
fn kept_where(ty: Ty, sole: bool) -> bool {
    let kept = |t: Ty| kept_where(t, sole);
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
        Ty::Host(h) => h.repr == Repr::Handle || ty.is_float_vector(),
        Ty::Struct(s) => (sole || !s.unique) && s.fields.iter().all(|(_, t)| kept(*t)),
        Ty::Payload(p) => p
            .cases
            .iter()
            .all(|(_, fields)| fields.iter().all(|(_, t)| kept(*t))),
        Ty::Opt(t) => kept(*t),
        Ty::List(t) => kept(*t),
        Ty::Map(kv) => kept(kv.0) && kept(kv.1),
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
        Lack::CarrierEventWaits => Diagnostic::error(
            "P0981",
            at,
            format!("this host wakes a wait only on its own events and the ones it fires: nothing tells this paused call `{what}` came from another one"),
        )
        .help("hear the event in a handler on that unit, and set a var this code can `wait until`"),
        Lack::Random => Diagnostic::error(
            "P0982",
            at,
            "this host draws no random numbers, so `random` can't be called here",
        )
        .help("compute the value from what the script keeps, or ask the host for one through a function it offers"),
        Lack::ModCalls
        | Lack::OtherCarriers
        | Lack::Finding
        | Lack::FindingNear
        | Lack::TraitsNear => return None,
        Lack::ModsLoaded => Diagnostic::error(
            "P0984",
            at,
            format!("`if mod {what}` asks whether `{what}` is loaded, and this host doesn't say which mods are"),
        )
        .help("depend on the mod without `optional = true`, so it is always there"),
        Lack::ModEventWaits => Diagnostic::error(
            "P0981",
            at,
            format!("`{what}` is another mod's event, and this host carries no event from another mod's run to a paused call"),
        )
        .help("hear the event in a handler that sets a var, and `wait until` the var"),
        Lack::StructDefaults => Diagnostic::error(
            "P0984",
            at,
            format!("{what}, whose default runs in the trait's mod, and this host carries no struct's value to another mod"),
        )
        .help("write the function in the struct, or offer the trait from a unit, whose thing the host carries"),
        Lack::Events => Diagnostic::error(
            "P0984",
            at,
            format!("this host runs no handlers of events, so nothing would hear `{what}`"),
        )
        .help("call the function that should run instead of raising an event"),
        Lack::FindingByTrait => Diagnostic::error(
            "P0989",
            at,
            format!("`{what}` finds what offers a trait, and this host lists no mod's offers"),
        )
        .help("call the unit you mean by name, or keep the things you need in a var as they are given to you"),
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
        Lack::Conserved
        | Lack::KeptVars
        | Lack::KeptUnique
        | Lack::CarrierCallWaits
        | Lack::CarrierCallEffects
        | Lack::ModCallWaits => {
            return None;
        }
    })
}

/// The refusal of a call (`earn`) onto a unit the host can't reach from here:
/// another mod's (`module`, [`Lack::ModCalls`]), or one on another carrier
/// (`carrier`, the host's noun for it, [`Lack::OtherCarriers`]).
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

/// P0984 at `at`: a call of `name` onto another carrier's unit, whose code `what`
/// ("starts a task", "calls `ring`, which emits `rung`") at `place` (its file and
/// line), on a host that runs the call inside the caller's run
/// ([`Lack::CarrierCallEffects`]). `carrier` is the host's noun for one.
pub fn carrier_effect_refusal(
    at: TextRange,
    name: &str,
    what: &str,
    place: (&str, u32),
    carrier: &str,
) -> Diagnostic {
    Diagnostic::error(
        "P0984",
        at,
        format!(
            "`{name}` {what} ({} line {}), and this host runs a call onto another {carrier}'s unit inside this run: what it starts or emits would be this {carrier}'s",
            place.0, place.1
        ),
    )
    .help("have that unit start or emit in its own code: set a `pub var` of it that a handler there acts on")
}

/// P0980 at `at`: a call of `name`, a function that waits, into another mod
/// (`module`, [`Lack::ModCallWaits`]) or onto another carrier's unit
/// ([`Lack::CarrierCallWaits`]).
/// `carrier` is the host's noun for one.
pub fn remote_wait_refusal(
    at: TextRange,
    name: &str,
    module: Option<&str>,
    carrier: &str,
) -> Diagnostic {
    let (message, help) = match module {
        Some(m) => (
            format!(
                "`{name}` is `{m}`'s and waits, and this host carries no answer from another mod's run back to a paused call: it can't keep this call paused"
            ),
            format!(
                "have `{m}` give back at once, and wait in this mod's own code: `wait until` a `pub var` of it changes"
            ),
        ),
        None => (
            format!(
                "`{name}` waits, and this host runs a call onto another {carrier}'s unit inside this run: it can't keep that call paused"
            ),
            "let that unit wait in its own code: set a `pub var` of it that its own code waits for with `wait until`".to_string(),
        ),
    };
    Diagnostic::error("P0980", at, message).help(help)
}

/// What a body reaches past its own carrier that `prelude`'s limits refuse, built in
/// more places than the checker types it: asking whether a carrier carries units
/// (`with Health`, in a match arm, an `if let` or a loop's filter;
/// [`Lack::OtherCarriers`], P0984), and finding by distance ([`Lack::FindingNear`],
/// [`Lack::TraitsNear`], P0989). The checker refuses the rest where it types them: a call onto another
/// carrier's unit ([`remote_refusal`]), `other.Health?` ([`carried_refusal`]) and
/// finding every carrier of a unit ([`finding_refusal`]). It asks this of a body with
/// no other error, so a limit never hides a script's own mistake.
pub fn reaches(prelude: &HostPrelude, stmts: &[Stmt]) -> Vec<Diagnostic> {
    let limits = &prelude.limits;
    let (others, near, traits_near) = (
        limits.lacks(Lack::OtherCarriers),
        limits.lacks(Lack::FindingNear),
        limits.lacks(Lack::TraitsNear),
    );
    let mut out = Vec::new();
    if !(others || near || traits_near) {
        return out;
    }
    let words = prelude.words();
    let (carrier, holder) = (words.noun("carrier"), words.noun("holder"));
    walk(stmts, &mut |node| {
        let Node::Expr(e) = node else { return true };
        match &e.kind {
            ExprKind::Has { with, .. } if others => {
                let names: Vec<&str> = with.iter().map(String::as_str).collect();
                out.push(carried_refusal(e.range, &names, carrier, holder));
            }
            ExprKind::Query {
                of: QueryOf::Unit(_),
                region: Some(_),
            } if near => {
                out.push(
                    Diagnostic::error(
                        "P0989",
                        e.range,
                        format!(
                            "this host knows no {carrier}'s place, so it can't find one by distance"
                        ),
                    )
                    .help("find them all, and measure how far each one is"),
                );
            }
            ExprKind::Query {
                of: QueryOf::Trait(_),
                region: Some(_),
            } if traits_near => {
                out.push(
                    Diagnostic::error(
                        "P0989",
                        e.range,
                        "this host lists what offers a trait, not where it is, so it can't find one by distance",
                    )
                    .help(format!(
                        "find the {carrier}s of a unit near the place, and ask each one for the trait"
                    )),
                );
            }
            _ => {}
        }
        true
    });
    out
}

/// P0984 at `at`: asking whether a carrier carries `units` (`other.Health?`, `with
/// Health`), on a host that keeps one copy of each unit ([`Lack::OtherCarriers`]).
/// `carrier` and `holder` are the host's nouns.
pub fn carried_refusal(at: TextRange, units: &[&str], carrier: &str, holder: &str) -> Diagnostic {
    let names = units
        .iter()
        .map(|u| format!("`{u}`"))
        .collect::<Vec<_>>()
        .join(", ");
    Diagnostic::error(
        "P0984",
        at,
        format!(
            "this host can't say whether {} carries {names}: it keeps one copy of each {holder}, on its own {carrier}",
            a(carrier)
        ),
    )
    .help("do the work in the unit's own code, or name a unit on this one with `needs`")
}

/// P0989 at `at`: finding every carrier of `unit` (`world.all`, `world.count`,
/// `nearby`) on a host that lists none ([`Lack::Finding`]). `carrier` is the host's
/// noun.
pub fn finding_refusal(at: TextRange, unit: &str, carrier: &str) -> Diagnostic {
    Diagnostic::error(
        "P0989",
        at,
        format!("this host keeps no list of what carries `{unit}`, so it can't find every {carrier} that does"),
    )
    .help(format!("keep each {carrier} you need in a var as your code meets it"))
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
                    format!(
                        "`{name}` is a conserved type, and this host keeps no ledger to keep one in"
                    ),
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
            let ty = crate::items::type_name_with(prelude, conserved, v.ty);
            if let Some(d) = var_refusal(limits, persist_word, u, v, &ty) {
                out.push((u.file.clone(), d));
            }
        }
        // A struct's function left to a dependency's trait's default [stage 39].
        if limits.lacks(Lack::StructDefaults) && matches!(u.holder, crate::items::Holder::Struct(_))
        {
            for f in &u.fns {
                let Some(d) = f.default_of.as_ref().filter(|d| d.in_its_mod) else {
                    continue;
                };
                let Some(t) = prelude.traits.iter().position(|t| t.name == d.trait_name) else {
                    continue;
                };
                let what = format!(
                    "struct `{}` leaves `{}` to `{}`'s default",
                    u.name,
                    d.function,
                    prelude.trait_name(t as u16)
                );
                if let Some(diag) = refusal(Lack::StructDefaults, u.name_range, &what) {
                    out.push((u.file.clone(), diag));
                }
            }
        }
    }
    out
}

/// What the host refuses of var `v` of unit `u`: a value it can't keep between runs
/// (P0985), else a persisted var of a type it doesn't keep (P0987). `ty` is its type's
/// name.
fn var_refusal(
    limits: &Limits,
    persist_word: &str,
    u: &UnitSig,
    v: &crate::items::VarSig,
    ty: &str,
) -> Option<Diagnostic> {
    if v.ty.is_error() {
        return None;
    }
    let ledger = !limits.lacks(Lack::KeptUnique);
    let kept = match limits.lacks(Lack::KeptVars) {
        true => kept_between_runs(v.ty, ledger),
        false => ledger || !holds_unique(v.ty),
    };
    if !kept {
        let d = if holds_unique(v.ty) && ledger {
            Diagnostic::error(
                "P0985",
                v.name_range,
                format!(
                    "`{}` would keep a unique value as `{}`, and this host's ledger keeps one only as a var's own value or a map's value",
                    v.name, ty
                ),
            )
            .help("keep it in a var of its own type, or in a map by a key (`[int: T]`)")
        } else if holds_unique(v.ty) {
            Diagnostic::error(
                "P0985",
                v.name_range,
                format!(
                    "`{}` would keep a unique value (its type is `{}`), and this host can't keep one between runs",
                    v.name, ty
                ),
            )
            .help("hold the unique value in a local while a run uses it, and keep its plain fields in the var")
        } else {
            Diagnostic::error(
                "P0985",
                v.name_range,
                format!(
                    "this host can't keep a var of type `{}` between runs: it keeps numbers, quantities, bools, strings, enums, structs, entities, optionals, lists and maps of these, and its handles and points",
                    ty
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
        Persisted::Values if kept_in_store(v.ty, ledger) => return None,
        Persisted::Nothing => format!(
            "`{}.{}` is marked `{persist_word}`, and this host has no store to keep it in",
            u.name, v.name
        ),
        Persisted::Values => {
            let ty = a(ty);
            let (article, ty) = ty.split_once(' ').unwrap_or(("a", &ty));
            format!(
                "`{}.{}` is marked `{persist_word}`, and this host's store can't keep {article} `{ty}`: it keeps numbers, quantities, bools, strings and enums, and structs, optionals, lists and maps of them",
                u.name, v.name
            )
        }
    };
    let help = match limits.persisted {
        // A value that stands for something only while the host runs is kept as a
        // plain value it can be found again by.
        Persisted::Values => format!(
            "save a plain value that stands for it instead (a number or a name), and work `{name}` out from it when the script starts; or don't mark `{name}` `{persist_word}`",
            name = v.name
        ),
        _ => format!(
            "don't mark the var `{persist_word}`: it is kept while the host runs the script, and starts again after"
        ),
    };
    Some(Diagnostic::error("P0987", v.name_range, message).help(help))
}
