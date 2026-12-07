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
//! - each component's state lives in a frame in the module's own memory, made at
//!   the first call and kept for the instance's life (nothing is saved: a host
//!   that keeps state calls its own store);
//! - the world's entry export (`run(entry: string) -> s64`) runs a body by its
//!   qualified name and gives back its `int` result, or 0;
//! - a run that faults traps; the debug section (`patina.debug`) says where.
//!
//! What it doesn't do yet: run code that waits (a task needs a host that wakes it,
//! which a data-only host has no way to say), host ops (`random`), and conserved
//! values. A mod that uses them fails to link with the reason.

mod link;
mod load;

use std::any::Any;
use std::collections::BTreeMap;

use patina_backend::{HostBackend, LinkInput, Linked, PreludeSource};
use patina_host::{BindingId, HostBundle};
use patina_sema::HostPrelude;
use wit_parser::{Resolve, WorldId};

use crate::abi::CallPlan;

/// The custom section a generic host's runtime reads a module's debug records from.
pub const DEBUG_SECTION: &str = "patina.debug";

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
        })
    }

    /// How each host function the prelude declares is called, by binding.
    pub fn plans(&self) -> &BTreeMap<BindingId, CallPlan> {
        &self.plans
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
