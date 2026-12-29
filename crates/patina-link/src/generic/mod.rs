//! The generic backend: a [`HostBackend`] for any host that describes itself in
//! data alone, with no backend code of its own.
//!
//! A host publishes a bundle (its `host.json` with a `surface` and a `guest`
//! section, and its WIT) and a prelude. [`GenericBackend::new`] reads them and
//! matches every host function the prelude declares with its WIT function
//! ([`crate::abi`]); a host function the generic lowering can't carry is refused
//! there, with the reason, never at a mod's build. A link then makes a component
//! of the guest world `host.json` names:
//!
//! - each call of a host function is a call of its glue, which calls the import
//!   the canonical ABI's way;
//! - each run makes its units' frames fresh and resets the heap when it ends, so
//!   memory doesn't grow with the runs; between runs a unit's vars are kept as
//!   bytes ([`crate::state`]), in a kept region of the module's memory for a host
//!   of singletons, or in the host, by unit and handle, for a host that keeps
//!   instances (`guest.instances`: one copy of a unit per entity) ([`keep`]);
//! - the world's entry export (`run(entry: string) -> s64`, or `run(entry:
//!   string, handle: u64) -> s64` on a host of instances) runs a body by its
//!   qualified name, about the handle, and gives back its `int` result, or 0;
//! - a run that faults traps; the debug section (`patina.debug`) says where;
//! - the core's `print(…)` writes through the member `guest.print` names;
//! - a var a persist modifier marks is loaded through `guest.persist.load` when its
//!   frame is made and saved through `guest.persist.save` after each run, under its
//!   key (`Counter.best`), as bytes the host keeps: [`persist`];
//! - what `emit` raises is heard after the run, by every handler of the event, in
//!   the order raised;
//! - a call that can fail, and fails, is undone: the frames it changed are put
//!   back and what it raised is dropped ([`undo`]);
//! - a call through a trait value works out its struct among the mod's own
//!   ([`trait_fns`]), and, on a host that names `guest.mods.call-struct`, reaches
//!   another mod's struct through the host, the value keyed by the struct's mod
//!   ([`calls`]);
//! - on a host that keeps instances, code reaches another carrier's units: asks
//!   whether it carries one (`other.Health?`), reads and writes its `pub var`s and
//!   calls its `pub fn`s, each a run of its own inside the caller's ([`remote`]);
//! - on a host that names `guest.find`, code finds every carrier of a unit
//!   (`world.all(Health)`, `world.count`) and those near a place (`world.all(Health,
//!   within:, of:)`, `nearby`) ([`find`]);
//! - `random(…)` draws from the host's seeded draw, on a host that names
//!   `guest.random`: the backend passes the call's site and the run's subject, and
//!   the host answers a number in the range;
//! - code that waits (`wait`, `wait first`, `start`) is kept paused in the unit's
//!   state and resumed by the host's `resume`, on a host that names
//!   `guest.tasks` ([`paused`]);
//! - a host of singletons can save and load the module's whole state through its
//!   `guest.snapshot` exports;
//! - the host fires the events of its profile's `surface.events` through its
//!   `guest.fire` export, their values as bytes ([`Payload`]), and runs the handlers
//!   of the event as it runs a raise's;
//! - a paused call waits for an event of its own carrier's units (`wait opened`,
//!   `wait door.opened`) or one the host fires (`wait knock`), alone, with
//!   `at_most:`, or as an arm of `wait first`: the run that raises it wakes the call,
//!   which takes it at the next resume ([`paused`]);
//! - state saved by another build of the mod is carried into this one: each var by
//!   its name or an old name, kept, widened or started again, a struct field by
//!   field and an enum by its case's name ([`crate::carry`]), and each paused call
//!   where this build has its wait; [`GenericLinked::carried_from`] says what became
//!   of them, for a host that swaps a running mod's code;
//! - on a host of singletons that keeps persisted vars (`guest.persist`), they are a
//!   saved part the shape ledger versions, and a unit's `upgrade(old)` runs when the
//!   store kept them at an older release's version ([`releases`]);
//! - on a host that names `guest.mods`, mods work together ([`calls`]): a call into a
//!   dependency's function goes through the host to the mod that serves it, a call
//!   through a trait reaches whichever mod's unit offers it, `world.all(Opens)` and
//!   `other.Opens?` find offers through the host, and `if mod` asks it;
//! - on a host that names `guest.ledger`, conserved amounts are kept in the host's
//!   ledger, by cell, and every run is a transaction of it, a call that can fail one
//!   inside it ([`ledger`]); a var keeps an amount, and a unique struct's plain
//!   fields.
//!
//! What it doesn't do yet: a wait for another carrier's event, vars beyond plain
//! values (and, without `guest.ledger`, amounts and unique values), finding what
//! offers a trait by distance, upgrades on a host of instances or without
//! `guest.persist`, and, on a host whose `guest` names no `mods`, calls into another
//! mod ([`calls`]). It says so in the prelude it
//! gives the checker ([`limits`]), which refuses each where it is written; the
//! link's own refusals stay, for a script that reached it anyway (a compiler bug).

pub mod calls;
mod events;
mod faults;
pub mod find;
pub mod guest;
mod identity;
mod keep;
pub mod ledger;
mod link;
mod load;
mod marks;
mod members;
pub mod paused;
mod payload;
pub mod persist;
pub mod releases;
mod remote;
pub mod sites;
mod tasks_load;
mod traits;
pub mod transactions;
mod undo;

pub use events::{
    EventLines, EventsBetween, HeardOf, Hearing, event_decoders, event_table_lines, hearings,
};
pub use identity::UnitNames;
pub use keep::InstanceCalls;
pub use paused::TaskCalls;
pub use payload::Payload;
pub use traits::{longest_key, trait_fns};

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};

use patina_backend::{HostBackend, LinkInput, Linked, PartKinds, PreludeSource, SavedPart};
use patina_host::{BindingId, HostBundle};
use patina_sema::limits::{Lack, Limits, ModEventWaits, Persisted};
use patina_sema::{HostPrelude, UnitSig};
use wit_parser::{Resolve, WorldId};

use crate::abi::CallPlan;

/// The custom section a generic host's runtime reads a module's debug records from.
pub const DEBUG_SECTION: &str = "patina.debug";

/// The shape `guest.random` names: `func(site: u64, subject: u64, low: s64, high:
/// s64) -> s64`.
const RANDOM_SHAPE: &str = "func(u64, u64, s64, s64) -> s64";

/// The shape `guest.fault` names: `func(site: option<u32>, why: string)`.
const FAULT_SHAPE: &str = "func(option<u32>, string)";

/// What a generic link gives its host beside the component (`Linked::host`): the
/// mod's units, whose handlers say what a host's runner runs, and when (each unit's
/// `on start`, its timers). A runner reads it with [`GenericLinked::of`].
#[derive(Clone, Debug)]
pub struct GenericLinked {
    pub units: Vec<patina_sema::UnitSig>,
    /// Each unit's vars as another build reads them: what a host compares when it
    /// loads state another build saved, or swaps a running mod's code
    /// ([`GenericLinked::carried_from`]).
    pub shapes: Vec<crate::carry::UnitShape>,
    /// The mod's waits: where a paused call may be stopped, which another build
    /// must have for the call to go on there.
    pub waits: Vec<crate::carry::WaitShape>,
    /// What the mod serves to other mods, calls of them and offers: what a host
    /// registers it by to route calls between mods ([`calls::Router`]). Empty on a
    /// host whose `guest` names no `mods.call`.
    pub calls: calls::CallTable,
    /// The version each unit's persisted vars are kept at, by unit (0 for a unit
    /// that keeps none): what a host that loads them itself compares a kept copy's
    /// version with, to run the unit's upgrade ([`releases`]).
    pub versions: Vec<u16>,
    /// The enums the units' `upgrade(old)`s read as an older release saved them
    /// (`Weather as saved`), in the order their types number them after the mod's own.
    pub saved_enums: Vec<patina_sema::prelude::EnumSig>,
}

impl GenericLinked {
    /// What the generic backend's link gave beside the component, if `linked` is
    /// its.
    pub fn of(linked: &Linked) -> Option<&GenericLinked> {
        linked.host.downcast_ref()
    }

    /// What this build makes of the state `old` saved, var by var, as its decoders
    /// carry it ([`crate::carry::carry`]), then the functions whose paused calls
    /// it drops ([`crate::carry::paused_dropped`]): the notes a host shows when it
    /// swaps `old`'s code for this one's, or loads `old`'s saved state. A var kept
    /// as it was says nothing.
    pub fn carried_from(&self, old: &GenericLinked) -> Vec<crate::carry::Carried> {
        let mut out = crate::carry::carry(&old.shapes, &self.shapes);
        out.extend(crate::carry::paused_dropped(&old.waits, &self.waits));
        out
    }
}

/// The backend of a host described in data alone: its bundle and prelude in, a
/// component out. A host program makes one with [`GenericBackend::new`] and hands
/// it to the compiler's database as its `Arc<dyn HostBackend>`.
pub struct GenericBackend {
    id: String,
    bundle: HostBundle,
    prelude: HostPrelude,
    prelude_source: PreludeSource,
    resolve: Resolve,
    world: WorldId,
    /// The world's entry export, as the core module exports it.
    entry: String,
    /// How each host function the prelude declares is called, by binding.
    plans: BTreeMap<BindingId, CallPlan>,
    /// The members `host.json`'s `guest` section routes the core's `print` and
    /// persisted vars through.
    guest: guest::GuestCalls,
    /// How the host keeps each unit's state for each of its handles, when it
    /// keeps instances (`guest.instances`).
    instances: Option<InstanceCalls>,
    /// How the host resumes paused calls (`guest.tasks`).
    tasks: Option<TaskCalls>,
    /// The exports a host of singletons saves and loads the module's state through
    /// (`guest.snapshot`): the state's giver, then its taker.
    snapshot: Option<(String, String)>,
    /// The export the host fires the events of its `surface.events` through
    /// (`guest.fire`).
    fire: Option<String>,
    /// How mods reach each other through the host (`guest.mods`).
    mods: calls::ModCalls,
    /// The host's seeded draw `random(…)` calls (`guest.random`).
    random: Option<patina_wasm::abi::CoreSig>,
    /// Where a run that faults says why before it traps (`guest.fault`).
    fault: Option<patina_wasm::abi::CoreSig>,
    /// How the host finds carriers (`guest.find`).
    find: find::FindCalls,
    /// The host's transactions: every run is one (`guest.transactions`).
    transactions: Option<transactions::TransactionCalls>,
    /// The host's ledger, which keeps conserved amounts (`guest.ledger`).
    ledger: Option<ledger::LedgerCalls>,
}

impl GenericBackend {
    /// How the host keeps what crosses a release of a mod: in each copy's bytes on a
    /// host of instances that releases builds over them (`guest.instances.upgrade`),
    /// in its store on one that keeps persisted vars (`guest.persist`).
    pub(super) fn releasing(&self) -> releases::Releasing<'_> {
        match (&self.instances, &self.guest.persist) {
            (Some(i), _) if i.upgrade.is_some() => releases::Releasing::Copies,
            (None, Some(p)) => releases::Releasing::Store(p),
            _ => releases::Releasing::Nothing,
        }
    }

    /// The backend of host `id` (`toy`), from its bundle and its prelude's source.
    /// Fails with the reason when the prelude doesn't check, the bundle names no
    /// guest world or entry, or a host function's WIT is one the generic lowering
    /// can't carry.
    pub fn new(
        id: impl Into<String>,
        bundle: HostBundle,
        prelude_source: PreludeSource,
    ) -> Result<Self, String> {
        let loaded = load::load(&bundle, &prelude_source)?;
        Ok(GenericBackend {
            id: id.into(),
            bundle,
            prelude: loaded.prelude,
            prelude_source,
            resolve: loaded.resolve,
            world: loaded.world,
            entry: loaded.entry,
            plans: loaded.plans,
            guest: loaded.guest,
            instances: loaded.instances,
            tasks: loaded.tasks,
            snapshot: loaded.snapshot,
            fire: loaded.fire,
            mods: loaded.mods,
            random: loaded.random,
            fault: loaded.fault,
            find: loaded.find,
            transactions: loaded.transactions,
            ledger: loaded.ledger,
        })
    }

    /// How each host function the prelude declares is called, by binding.
    pub fn plans(&self) -> &BTreeMap<BindingId, CallPlan> {
        &self.plans
    }

    /// Whether the host keeps instances: a copy of each unit for each handle, its
    /// entry given the handle (`run(entry: string, handle: u64) -> s64`).
    pub fn keeps_instances(&self) -> bool {
        self.instances.is_some()
    }

    /// How the host resumes paused calls, when it does (`guest.tasks`).
    pub fn tasks(&self) -> Option<&TaskCalls> {
        self.tasks.as_ref()
    }

    /// What this backend can't carry of the language, as the prelude it gives the
    /// checker says ([`patina_sema::limits`]): a host that checks scripts with an
    /// interpreter's front end gives the front end these too, so both refuse alike.
    pub fn limits(&self) -> &Limits {
        &self.prelude.limits
    }
}

/// What a host's `guest` section declares, as the generic backend's limits read it.
pub(super) struct Declared<'a> {
    /// The members `print` and persisted vars go through.
    pub calls: &'a guest::GuestCalls,
    /// It keeps instances (`guest.instances`).
    pub instances: bool,
    /// It releases builds over the instances it keeps (`guest.instances.upgrade`).
    pub releases: bool,
    /// It resumes paused calls (`guest.tasks`).
    pub tasks: bool,
    /// It carries answers to paused calls between runs (`guest.tasks.signals`).
    pub signals: bool,
    /// How mods reach each other (`guest.mods`).
    pub mods: &'a calls::ModCalls,
    /// It draws numbers (`guest.random`).
    pub random: bool,
    /// How it finds carriers (`guest.find`).
    pub find: &'a find::FindCalls,
    /// It keeps a ledger (`guest.ledger`).
    pub ledger: bool,
}

/// What the generic backend can't carry for a host that declares `d`. Always: vars
/// beyond plain values, and finding what offers a trait by distance. Conserved
/// amounts and vars that keep a unique value without `guest.ledger`.
/// On a host that keeps no instances, reaching a unit on another carrier (it keeps
/// one copy of each unit). Upgrades on a host that keeps no persisted vars, or keeps
/// instances it releases no builds over (no `guest.instances.upgrade`); one that
/// does keeps every var ([`Persisted::Any`]).
/// Across carriers, on a host that keeps instances: a call of a function that
/// waits, or whose code starts a task or raises an event, unless it routes calls
/// (`guest.mods.call`, a call then a run of its own on that carrier) and, for one
/// that waits, carries answers (`guest.tasks.signals`); and a wait on another
/// carrier's event, unless it carries answers (the event's run signals it). Finding every carrier of a unit without
/// `guest.find.all`, and by distance without `guest.find.near`; `random` without
/// `guest.random`. Code that pauses on a host with no `guest.tasks`, and `print` on
/// one with no `guest.print`. A persisted var is kept only of a type a store keeps
/// ([`patina_sema::limits::kept_in_store`]), and none without `guest.persist`.
/// Calls into another mod without `guest.mods.call`, `if mod` without
/// `guest.mods.loaded`, finding what offers a
/// trait without `guest.mods.things`, hearing an event without
/// `guest.mods.raise`, and calling another mod's function that waits, or waiting
/// for another mod's event, without `guest.tasks.signals` (the latter also without
/// `guest.mods.raise`). A struct that leaves a dependency's trait's function to its
/// default without `guest.mods.call-struct`, which carries a struct's value to
/// another mod. It builds waits for another mod's event, carrying the
/// event itself ([`ModEventWaits::Sent`]). The checker refuses each where it is written,
/// so none reaches [`link`] as its refusal.
pub(super) fn limits(d: &Declared<'_>) -> Limits {
    let mut lacks: BTreeSet<Lack> = [Lack::KeptVars].into();
    let lacking = [
        // A struct's value reaches another mod's code only through the host
        // (`guest.mods.call-struct`): without it, a call through a trait value
        // reaches the mod's own structs alone.
        (d.mods.call_struct.is_none(), Lack::StructDefaults),
        (d.mods.call.is_none(), Lack::ModCalls),
        (d.mods.loaded.is_none(), Lack::ModsLoaded),
        (d.mods.things.is_none(), Lack::FindingByTrait),
        // Offers near a place: `guest.mods.near` knows where they are.
        (d.mods.near.is_none(), Lack::TraitsNear),
        // A handler hears a raise only through the host, its own mod's too.
        (d.mods.raise.is_none(), Lack::Events),
        (!d.instances, Lack::OtherCarriers),
        (d.find.all.is_none(), Lack::Finding),
        (d.find.near.is_none(), Lack::FindingNear),
        (!d.random, Lack::Random),
        (!d.ledger, Lack::Conserved),
        (!d.ledger, Lack::KeptUnique),
        (!d.tasks, Lack::Pausing),
        (!d.tasks, Lack::EventWaits),
        // A paused call into another mod is answered from the callee's own run.
        (!d.signals, Lack::ModCallWaits),
        // A call onto another carrier is a run of its own only through the host,
        // and a paused one is answered from that run; a wait on another carrier's
        // event is woken by that carrier's run.
        (
            !d.instances || d.mods.call.is_none(),
            Lack::CarrierCallEffects,
        ),
        (
            !d.instances || d.mods.call.is_none() || !d.signals,
            Lack::CarrierCallWaits,
        ),
        (!d.instances || !d.signals, Lack::CarrierEventWaits),
        // A wait for another mod's event is woken by what the raising mod's run
        // sends on (`events`): the host carries events between mods, and answers.
        (d.mods.raise.is_none() || !d.signals, Lack::ModEventWaits),
        (d.calls.print.is_none(), Lack::Printing),
        // An older copy is what the store kept of a unit's persisted vars, which
        // a module of singletons loads, or a copy a host of instances keeps and
        // releases builds over ([`releases`]).
        (
            if d.instances {
                !d.releases
            } else {
                d.calls.persist.is_none()
            },
            Lack::Upgrades,
        ),
    ];
    lacks.extend(lacking.into_iter().filter(|(l, _)| *l).map(|(_, x)| x));
    let persisted = match (&d.calls.persist, d.releases) {
        (_, true) => Persisted::Any,
        (None, false) => Persisted::Nothing,
        (Some(_), false) => Persisted::Values,
    };
    Limits {
        lacks,
        persisted,
        mod_event_waits: ModEventWaits::Sent,
    }
}

impl HostBackend for GenericBackend {
    fn id(&self) -> &str {
        &self.id
    }

    fn bundle(&self) -> &HostBundle {
        &self.bundle
    }

    fn prelude(&self) -> HostPrelude {
        self.prelude.clone()
    }

    fn prelude_source(&self) -> PreludeSource {
        self.prelude_source.clone()
    }

    fn debug_section(&self) -> &str {
        DEBUG_SECTION
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn saved_parts(&self, holder: &UnitSig) -> Vec<SavedPart> {
        releases::saved_part(holder, self.releasing())
            .into_iter()
            .collect()
    }

    fn part_kinds(&self, holder: &UnitSig, part: &SavedPart, prelude: &HostPrelude) -> PartKinds {
        PartKinds {
            kinds: part
                .members
                .iter()
                .map(|&i| releases::copy_kind(part.member(holder, i).1, prelude))
                .collect(),
        }
    }

    fn link(&self, input: &LinkInput<'_>) -> Result<Linked, String> {
        // A trait value crosses keyed by its struct's mod, on a host that carries a
        // struct's value to another mod ([`calls`]): any mod calls through it.
        let keyed = (self.mods.call_struct)
            .as_ref()
            .map(|_| traits::longest_key(input.prelude).unwrap_or(0));
        crate::wire::with_keyed_traits(keyed, || link::link(self, input))
    }
}
