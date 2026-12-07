//! What a backend links a mod from, and what it gives back.

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};

use patina_ir::lower::Lowered;
use patina_ir::{Module, SourceFile, SrcPos};
use patina_sema::{HostPrelude, UnitSig};

use crate::BodyRef;
use crate::ledger::ShapeLedger;

/// Where a handler's code makes one effect the host compares between machines
/// (`patina_sema::dialect::EffectSite`, placed in the mod's files).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EffectRecord {
    /// The name the host's records carry for the handler.
    pub handler: String,
    /// The host's kind of effect.
    pub kind: u8,
    /// What it is about: a part's full key, a cooldown's key, a cue's key.
    pub key: String,
    /// A field of what `key` names, by its index there.
    pub field: u32,
    /// Where: the file's index in the module's files, the line and the column.
    pub pos: SrcPos,
}

/// Everything the compiler's core knows of a mod once its bodies are lowered: what a
/// backend links it from ([`crate::HostBackend::link`]). All of it is the core's
/// own data; what a host derives from it (its declarations, its glue) is the
/// host's to work out.
pub struct LinkInput<'a> {
    pub mod_id: &'a str,
    /// The namespace the mod keys its components, parts, events and amounts in: its
    /// `mod.toml`'s `namespace`, else its id [K1]. Its functions are named by
    /// `mod_id`.
    pub key_ns: &'a str,
    pub files: Vec<SourceFile>,
    pub components: &'a [UnitSig],
    /// Each body's lowered function, by component index and which body.
    pub bodies: Vec<(usize, BodyRef, &'a Lowered)>,
    /// A part's persist version, by its local id.
    pub persist: &'a dyn Fn(&str) -> u16,
    /// The parts whose version is a development draft, by local id (D09; the
    /// engine's E1).
    pub drafts: &'a [String],
    /// The mod's shape ledger as the build read it, with the kinds this session
    /// adopted for rows written before kinds were recorded: every release's parts
    /// and the host's marks ([`crate::ledger::is_mark`]).
    pub ledger: &'a ShapeLedger,
    /// The platform nodes the mod's own operations use (`mod.toml`'s `[permissions]
    /// uses`): the host scopes a mod's `mod-self` operations by these.
    pub uses: &'a [String],
    /// The mod's `mod.toml` as written: the nodes and limits it declares
    /// (`[[permissions.declare]]`, `[[limits]]`) go in its declarations, where the
    /// engine reads them [TIER-2 A2]. None declares nothing.
    pub manifest: Option<&'a str>,
    /// The mod's amount types (`pub amount Coins`), by index.
    pub conserved: &'a [String],
    /// The amount types of `amounts` that are a dependency's, by index, each with
    /// its mod [X4; rung 13]. The rest are the mod's own.
    pub conserved_owners: &'a [(usize, String)],
    /// The dependencies' `pub` components the mod's code calls through the host,
    /// their functions named `<mod>::<Component>.<fn>` [X4; rung 13].
    pub foreign: &'a [UnitSig],
    /// The surface marks of the mod's functions (the host dialect's words, as
    /// `predicted`), by qualified name: what a backend declares of them to its
    /// runtime [K3; base-lib-4].
    pub marks: &'a BTreeMap<String, Vec<String>>,
    /// The host prelude with the mod's own enums after its own.
    pub prelude: &'a HostPrelude,
    /// Where handlers' code makes the effects the host compares between machines
    /// (the dialect's `HandlerEffects`, placed in the mod's files): a backend writes
    /// what its runtime reads of them ([`patina_ir::HostRecord`]).
    pub effects: Vec<EffectRecord>,
    /// What each body touches (`patina_sema::access`), by component index and
    /// which body. A body with no entry is taken to touch everything.
    pub access: BTreeMap<(usize, BodyRef), patina_sema::access::Access>,
    /// The mod's things are wide (`patina_ir::lower::wide_things`): as its bodies
    /// were lowered.
    pub wide_things: bool,
    /// The holders (by index) whose code reads a setting while it runs: a block
    /// among them reads its kind settings for its runs [B1].
    pub settings_read: BTreeSet<usize>,
    /// The components the mod's data lists for a realm's scope, by key
    /// (`game:questbook`; [`patina_sema::data::realm_listed`]) [O8; rung 13].
    pub realm_listed: BTreeSet<String>,
    /// Every memory kind's value type, by key (`Assets::memory_types`): how a
    /// creature's memory of a tick or a list is written and read [H6;
    /// creatures-1].
    pub memory_types: BTreeMap<String, patina_sema::brains::MemoryType>,
    /// The words the mod's data files write for `text` fields, as the data checker
    /// read them ([`patina_sema::data::DataCheck::texts`]): the mod's catalog's,
    /// since the engine keys words as their writer's [data-text-keys].
    pub data_texts: &'a [patina_sema::data::DataText],
    /// The mod's data files, by path under `data/`: the text its archetypes write
    /// for its components is read from them [data-text-keys].
    pub data: &'a BTreeMap<String, String>,
}

/// What the host keeps of a link besides what every host gives
/// ([`Linked::host`]): Manifold's declarations and contract summary, say. Its own
/// tools reach it by downcasting.
pub type HostLinked = Box<dyn Any + Send + Sync>;

/// A linked module: the component, and what goes with it.
pub struct Linked {
    /// The component the host loads.
    pub component: Vec<u8>,
    /// The core module inside it, before componentizing (for `--emit wasm` and
    /// tests).
    pub core: Vec<u8>,
    /// Text files the build writes beside the component, by path in the mod folder
    /// (Manifold's: each amount type's kind, `data/amount_kinds/coins.ron`).
    pub data_files: Vec<(String, String)>,
    /// The module as PIR, after host lowering (for `--emit pir` and tests).
    pub pir: Module,
    /// The saved parts declared as sent to players' machines, by local id: the
    /// reload check says when one starts or stops being sent.
    pub replicated_parts: Vec<String>,
    /// What else the host made of the link, for its own tools ([`HostLinked`]).
    pub host: HostLinked,
}
