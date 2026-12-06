//! What the compiler's core sees of a host's backend.
//!
//! A *host* is the program a Patina mod runs in (Manifold's engine, a Bevy game, a
//! test harness). Its backend turns the core's lowered bodies into something the
//! host loads, and answers the few questions the core asks of it along the way:
//! which of a holder's state the host saves, how a screen file binds the mod's
//! state, which names lowering spells host things with. The core asks them
//! through [`HostBackend`] and holds a backend as `Arc<dyn HostBackend>`, so the
//! database, the command line and the language server never name a host.
//!
//! This crate is the seam and the data that crosses it: the trait, which body is
//! which ([`BodyRef`]), what a link is given and gives back ([`LinkInput`],
//! [`Linked`]), and the shape ledger of saved parts ([`ledger`]). It sits below
//! the database so that every tool, and every host, can depend on it.

use std::any::Any;
use std::collections::BTreeMap;

use patina_host::HostBundle;
use patina_ir::lower::Names;
use patina_sema::{ComponentSig, Diagnostic, HostPrelude};

mod body;
mod data;
pub mod ledger;
mod link;
mod parts;

pub use body::BodyRef;
pub use data::{DataFiles, Written};
pub use ledger::{KindlessRow, ShapeLedger};
pub use link::{HostLinked, LinkInput, Linked};
pub use parts::{PartKinds, SavedPart, belongs_to};

/// What a backend keeps of one mod from one build to the next
/// ([`HostBackend::new_memory`]): the database holds it for the backend, and hands
/// it back at the next build. Manifold keeps the vars the last build's screens
/// showed, so that an edit taking one away is the script's error too.
pub type HostMemory = Box<dyn Any + Send + Sync>;

/// The host prelude as source: the file the checker reads the host's types and
/// functions from, which an editor shows for a definition in the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreludeSource {
    /// The file's name (`manifold.pta`).
    pub name: String,
    /// Its text.
    pub text: String,
}

/// What a screen check sees of the mod ([`HostBackend::check_screens`]).
pub struct ScreensIn<'a> {
    /// The namespace the mod keys its components in.
    pub key_ns: &'a str,
    /// The mod's components, blocks and holders, then its dependencies' `pub`
    /// components, as the checker numbers them.
    pub components: &'a [ComponentSig],
    /// The mod's scripts, by path in the mod (`scripts/counter.pta`).
    pub scripts: &'a BTreeMap<String, String>,
    /// The mod's screen files, by path in the mod (`assets/ui/hud/counter.ui.ron`).
    pub screens: &'a BTreeMap<String, String>,
}

/// What [`HostBackend::fill_names`] sees of the mod.
pub struct NamesIn<'a> {
    /// The mod's id: its functions are named by it.
    pub mod_id: &'a str,
    /// The namespace the mod keys its components, parts and events in.
    pub key_ns: &'a str,
    /// The mod's components, blocks and holders, then its dependencies' `pub`
    /// components, as the checker numbers them.
    pub components: &'a [ComponentSig],
}

/// A host's backend, as the compiler's core uses it.
///
/// A build parses, checks and lowers a mod by the host's prelude
/// ([`HostBackend::prelude`]); asks the backend which of each holder's state it
/// saves ([`HostBackend::saved_parts`]), to version it in the shape ledger; lets it
/// check the mod's screen files and name its host things for lowering; and then
/// hands it the lowered mod to link ([`HostBackend::link`]). Only `id`, `bundle`,
/// `prelude`, `prelude_source`, `debug_section`, `as_any` and `link` are required: a host that saves
/// no state, has no screens and needs no names of its own leaves the rest.
pub trait HostBackend: Send + Sync {
    /// The host's id (`manifold`): what a tool names it by.
    fn id(&self) -> &str;

    /// The host bundle the backend was made from: its description, contract and
    /// WIT.
    fn bundle(&self) -> &HostBundle;

    /// What the checker sees of the host: its types, functions and words.
    fn prelude(&self) -> HostPrelude;

    /// The host prelude as source, for the front end that checks a lone file and
    /// for an editor's definition in the host.
    fn prelude_source(&self) -> PreludeSource;

    /// The debug section's name in the components this backend links: what a
    /// shipped build strips.
    fn debug_section(&self) -> &str;

    /// The backend as [`Any`], for a host's own tools to reach its concrete type.
    fn as_any(&self) -> &dyn Any;

    /// A fresh [`HostMemory`] for a mod no build has seen.
    fn new_memory(&self) -> HostMemory {
        Box::new(())
    }

    /// The parts of `holder`'s state the host saves, which the shape ledger
    /// versions, in the order the host declares them. A holder whose state isn't
    /// saved has none. Each part's id follows [`SavedPart::local_id`]'s rule.
    fn saved_parts(&self, holder: &ComponentSig) -> Vec<SavedPart> {
        let _ = holder;
        Vec::new()
    }

    /// The kinds `part` of `holder` declares its fields with, by the `prelude` the
    /// mod is checked against: a changed kind is a new version of the part.
    fn part_kinds(
        &self,
        holder: &ComponentSig,
        part: &SavedPart,
        prelude: &HostPrelude,
    ) -> PartKinds {
        let _ = (holder, part, prelude);
        PartKinds {
            kinds: Vec::new(),
            kindless: KindlessRow::Adopt,
        }
    }

    /// Whether the host runs a call on another entity in its `read` mode: such a
    /// call is what its callee does, not a write [creatures-1 item 9, E3].
    fn calls_in_read(&self) -> bool {
        false
    }

    /// The platform nodes a mod holds without asking for them in its manifest,
    /// by the kind of mod `manifest` says it is.
    fn held_without_asking(&self, manifest: &str) -> &[&str] {
        let _ = manifest;
        &[]
    }

    /// The platform node a write to a block's properties needs (Manifold's
    /// `build.state`); empty for a host without blocks.
    fn block_state_node(&self) -> &str {
        ""
    }

    /// Check the mod's screen files against its state: what each binds must be
    /// there, and sent to the machine that shows it. `memory` is what the backend
    /// kept of the last build ([`HostMemory`]), for an edit that takes away what a
    /// screen showed. The diagnostics follow the mod's own, in the order said.
    fn check_screens(&self, cx: &ScreensIn<'_>, memory: &mut HostMemory) -> Vec<Diagnostic> {
        let _ = (cx, memory);
        Vec::new()
    }

    /// Fill in what lowering spells the host's things with, beyond the names every
    /// host has: the asset settings kept as ids, where each component's state is
    /// watched from, how text is written for its readers.
    fn fill_names(&self, names: &mut Names, cx: &NamesIn<'_>) {
        let _ = (names, cx);
    }

    /// How the host's data files name the mod's components and state, for an
    /// editor's rename and definition; none for a host without such files.
    fn data_files(&self) -> Option<&dyn DataFiles> {
        None
    }

    /// Link the lowered mod into what the host loads.
    fn link(&self, input: &LinkInput<'_>) -> Result<Linked, String>;

    /// Record in `ledger` what a publish of `linked` keeps for later releases
    /// besides its parts' shapes: a host's marks ([`ledger::is_mark`]).
    fn record_release(&self, linked: &Linked, ledger: &mut ShapeLedger) {
        let _ = (linked, ledger);
    }
}
