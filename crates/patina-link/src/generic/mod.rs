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
//!   key (`Counter.best`): [`guest`];
//! - what `emit` raises is heard after the run, by every handler of the event, in
//!   the order raised;
//! - a call that can fail, and fails, is undone: the frames it changed are put
//!   back and what it raised is dropped ([`undo`]);
//! - a call through a trait value works out its struct among the mod's own
//!   ([`trait_fns`]);
//! - on a host that keeps instances, code reaches another carrier's units: asks
//!   whether it carries one (`other.Health?`), reads and writes its `pub var`s and
//!   calls its `pub fn`s, each a run of its own inside the caller's, and finds every
//!   carrier of a unit (`world.all(Health)`) through `guest.instances.all`
//!   ([`remote`]);
//! - code that waits (`wait`, `wait first`, `start`) is kept paused in the unit's
//!   state and resumed by the host's `resume`, on a host that names
//!   `guest.tasks` ([`paused`]);
//! - a host of singletons can save and load the module's whole state through its
//!   `guest.snapshot` exports.
//!
//! What it doesn't do yet: code that waits for an event, a change or another mod's
//! call (each wake is a host's own), host ops (`random`), and conserved values. A
//! mod that uses them fails to link with the reason.

mod events;
pub mod guest;
mod keep;
mod link;
mod load;
pub mod paused;
mod remote;
mod tasks_load;
mod traits;
mod undo;

pub use keep::InstanceCalls;
pub use paused::TaskCalls;
pub use traits::trait_fns;

use std::any::Any;
use std::collections::BTreeMap;

use patina_backend::{HostBackend, LinkInput, Linked, PreludeSource};
use patina_host::{BindingId, HostBundle};
use patina_sema::HostPrelude;
use wit_parser::{Resolve, WorldId};

use crate::abi::CallPlan;

/// The custom section a generic host's runtime reads a module's debug records from.
pub const DEBUG_SECTION: &str = "patina.debug";

/// What a generic link gives its host beside the component (`Linked::host`): the
/// mod's units, whose handlers say what a host's runner runs, and when (each unit's
/// `on start`, its timers). A runner reads it with [`GenericLinked::of`].
#[derive(Clone, Debug)]
pub struct GenericLinked {
    pub units: Vec<patina_sema::UnitSig>,
}

impl GenericLinked {
    /// What the generic backend's link gave beside the component, if `linked` is
    /// its.
    pub fn of(linked: &Linked) -> Option<&GenericLinked> {
        linked.host.downcast_ref()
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
}

impl GenericBackend {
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

    fn link(&self, input: &LinkInput<'_>) -> Result<Linked, String> {
        link::link(self, input)
    }
}
