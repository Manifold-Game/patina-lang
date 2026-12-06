//! The Manifold host backend (docs/compiler-architecture.md, "The Manifold backend").
//!
//! Everything Manifold-specific is here: the Patina surface of its host (the prelude
//! and its lowerings, [`bindings`]), components as parts and the mod's declarations
//! ([`decls`]), the glue the engine calls and the lowering of host instructions
//! ([`glue`]), payload codecs from its schemas ([`codec`]), screen bindings checked
//! against the scripts ([`screens`]), and the package it loads ([`package`]). The rest
//! of the compiler knows only the host bundle's shape and the prelude's signatures.

pub mod assets;
pub mod bindings;
pub mod block_cells;
pub mod block_defs;
pub mod block_inventory;
pub mod blocks;
pub mod body;
pub mod brain_defs;
pub mod brushes;
pub mod calling;
pub mod carry;
pub mod client;
pub mod codec;
pub mod creature;
pub mod data_kinds;
pub mod data_time;
pub mod decls;
pub mod event_waits;
pub mod fill;
pub mod frames;
pub mod gizmos;
pub use patina_wasm::ship;
pub mod analytics;
pub mod day;
pub mod glue;
pub mod glue_ext;
pub mod hooks;
pub mod item_kinds;
pub mod items;
pub mod motion;
pub mod offers;
pub mod package;
pub mod perms;
pub mod predicted;
pub mod protect;
pub mod requests;
pub mod ron;
pub mod screens;
pub mod shapes;
pub mod start;
pub mod tasks;
pub mod timers;
pub mod upgrade;
pub mod wire;
pub mod world;
pub mod worlds;
pub mod xcalls;
pub mod zones;

use patina_host::HostBundle;
use patina_ir::lower::Lowered;
use patina_ir::{Module, SourceFile, frame, runtime};
use patina_sema::{ComponentSig, HostPrelude, Ty};
use wit_parser::{Resolve, WorldId};

use crate::bindings::Resolved;
use crate::decls::{DeclInput, HandlerDecl, Part, SystemDecl, parts, type_id};
use crate::glue::{DispatchEvent, Frame, Glue, SYSTEM_ENTITY, UseDispatch};

/// The producer named in the debug section.
pub const PRODUCER: &str = concat!("patina ", env!("CARGO_PKG_VERSION"));

/// The custom section Manifold's engine reads a module's debug records from, by
/// this name: its fault and trap lines, its cost labels and its predicted effects.
pub const DEBUG_SECTION: &str = "manifold.debug";

/// How Manifold's backend assembles a module: [`PRODUCER`] and [`DEBUG_SECTION`].
pub const ASSEMBLY: patina_wasm::AssembleOptions<'static> = patina_wasm::AssembleOptions {
    producer: PRODUCER,
    debug_section: DEBUG_SECTION,
};

/// Manifold's backend over one host bundle.
pub struct Backend {
    pub bundle: HostBundle,
    pub resolve: Resolve,
    pub world: WorldId,
    /// The world of a mod the engine calls functions of (its upgrades): the guest
    /// world and `plugin-calls`.
    pub world_calls: WorldId,
    /// And of a mod whose block types offer a trait: `plugin-block-calls` too [E7].
    pub world_block_calls: WorldId,
    /// And of a mod whose items offer a trait: `plugin-item-calls` too [items-1,
    /// R12.5]; the block calls' world on an engine without them.
    pub world_item_calls: WorldId,
    /// The same three worlds for a mod that declares no system on either side: without
    /// `plugin-systems`, which the engine never calls for it [rung 15].
    pub without_systems: Worlds,
    /// The six worlds above with `plugin-extensions` too: a mod with brushes, which
    /// extend the editor's `enki:brush` [E1; rung 16].
    pub brushes: Worlds,
    pub brushes_without_systems: Worlds,
    pub prelude: HostPrelude,
    pub resolved: Resolved,
    /// Where a brain file may name script code, and each place's shape: the
    /// host's table (E12).
    pub slots: brain_defs::Slots,
    /// The host's brain hook tables: its fail and exit codes (E10).
    pub hooks: patina_host::description::BrainHooks,
}

/// The world every Patina mod targets: every import a game module may use, and the
/// exports the engine calls.
fn guest_world(version: &str) -> String {
    format!(
        "package patina:guest;\n\nworld guest {{\n    include manifold:worlds/imports@{version};\n    export manifold:core/plugin-lifecycle@{version};\n    export manifold:ecs/plugin-systems@{version};\n}}\n\nworld guest-calls {{\n    include guest;\n    export manifold:ecs/plugin-calls@{version};\n}}\n"
    )
}

/// The worlds of a mod with brushes [E1; rung 16]: each world above with
/// `plugin-extensions`, with `plugin-systems` and without it (rung 15's), in a
/// package of its own, so that a mod without a brush is byte for byte what it was.
fn brush_worlds(version: &str) -> String {
    format!(
        "package patina:guest-brushes;\n\nworld guest-brushes-no-systems {{\n    include manifold:worlds/imports@{version};\n    export manifold:core/plugin-lifecycle@{version};\n    export manifold:interop/plugin-extensions@{version};\n}}\n\nworld guest-calls-brushes-no-systems {{\n    include guest-brushes-no-systems;\n    export manifold:ecs/plugin-calls@{version};\n}}\n\nworld guest-block-calls-brushes-no-systems {{\n    include guest-calls-brushes-no-systems;\n    export manifold:ecs/plugin-block-calls@{version};\n}}\n\nworld guest-brushes {{\n    include guest-brushes-no-systems;\n    export manifold:ecs/plugin-systems@{version};\n}}\n\nworld guest-calls-brushes {{\n    include guest-brushes;\n    export manifold:ecs/plugin-calls@{version};\n}}\n\nworld guest-block-calls-brushes {{\n    include guest-calls-brushes;\n    export manifold:ecs/plugin-block-calls@{version};\n}}\n"
    )
}

/// The world of a mod whose block types offer a trait: the guest world with
/// `plugin-calls` and `plugin-block-calls` [E7]. A package of its own, so that
/// every other mod's component, which carries its own package's worlds, is byte
/// for byte what it was.
fn block_calls_world(version: &str) -> String {
    format!(
        "package patina:guest-blocks;\n\nworld guest-block-calls {{\n    include manifold:worlds/imports@{version};\n    export manifold:core/plugin-lifecycle@{version};\n    export manifold:ecs/plugin-systems@{version};\n    export manifold:ecs/plugin-calls@{version};\n    export manifold:ecs/plugin-block-calls@{version};\n}}\n"
    )
}

/// The worlds of a mod whose items offer a trait [items-1, R12.5]: the block
/// calls' worlds with `plugin-item-calls`, with `plugin-systems` and without it,
/// and with brushes, in a package of its own, so that every other mod's
/// component is byte for byte what it was. Pushed only for an engine with
/// `features.item_offers`.
fn item_calls_worlds(version: &str) -> String {
    format!(
        "package patina:guest-items;\n\nworld guest-item-calls-no-systems {{\n    include manifold:worlds/imports@{version};\n    export manifold:core/plugin-lifecycle@{version};\n    export manifold:ecs/plugin-calls@{version};\n    export manifold:ecs/plugin-block-calls@{version};\n    export manifold:ecs/plugin-item-calls@{version};\n}}\n\nworld guest-item-calls {{\n    include guest-item-calls-no-systems;\n    export manifold:ecs/plugin-systems@{version};\n}}\n\nworld guest-item-calls-brushes-no-systems {{\n    include guest-item-calls-no-systems;\n    export manifold:interop/plugin-extensions@{version};\n}}\n\nworld guest-item-calls-brushes {{\n    include guest-item-calls-brushes-no-systems;\n    export manifold:ecs/plugin-systems@{version};\n}}\n"
    )
}

/// The worlds of a mod without systems: as [`Backend::world`],
/// [`Backend::world_calls`], [`Backend::world_block_calls`] and
/// [`Backend::world_item_calls`].
#[derive(Clone, Copy, Debug)]
pub struct Worlds {
    pub plain: WorldId,
    pub calls: WorldId,
    pub block_calls: WorldId,
    pub item_calls: WorldId,
}

/// The worlds of a mod that declares no system on either side: the three above
/// without `plugin-systems`, an export the engine would never call (its tool warns of
/// it) [rung 15]. A package of its own, as the block calls' is, so that every mod with
/// a system is byte for byte what it was.
fn without_systems_worlds(version: &str) -> String {
    format!(
        "package patina:no-systems;\n\nworld guest {{\n    include manifold:worlds/imports@{version};\n    export manifold:core/plugin-lifecycle@{version};\n}}\n\nworld guest-calls {{\n    include guest;\n    export manifold:ecs/plugin-calls@{version};\n}}\n\nworld guest-block-calls {{\n    include guest-calls;\n    export manifold:ecs/plugin-block-calls@{version};\n}}\n"
    )
}

/// Which body of a component.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BodyRef {
    Handler(usize),
    Fn(usize),
    /// The component's `upgrade(old)` [O5].
    Upgrade,
    /// The function the compiler made for a setting or `var` a brain names as a
    /// target, by its place in `patina_sema::brains::target_getters` [H2].
    Getter(usize),
    /// The check a block timer's code opens with when it reads only the world, by
    /// its handler's index: the block system asks it once for the type's blocks
    /// due in one world in one tick (`patina_sema::blocks::world_check`, the engine
    /// note of B4).
    Check(usize),
    /// A copy of generic function `.0` for the struct types a call gives it, the
    /// mod's `.1`th copy [X3; generics per type].
    Instance(usize, usize),
}

/// What a module is linked from.
pub struct LinkInput<'a> {
    pub mod_id: &'a str,
    /// The namespace the mod keys its components, parts, events and amounts in: its
    /// `mod.toml`'s `namespace`, else its id [K1]. Its functions are named by
    /// `mod_id`.
    pub key_ns: &'a str,
    pub files: Vec<SourceFile>,
    pub components: &'a [ComponentSig],
    /// Each body's lowered function, by component index and which body.
    pub bodies: Vec<(usize, BodyRef, &'a Lowered)>,
    /// A part's persist version, by its local id.
    pub persist: &'a dyn Fn(&str) -> u16,
    /// The parts whose version is a development draft, by local id (D09; the
    /// engine's E1).
    pub drafts: &'a [String],
    /// The platform nodes the mod's own operations use (`mod.toml`'s `[permissions]
    /// uses`): the host scopes a mod's `mod-self` operations by these.
    pub uses: &'a [String],
    /// The mod's `mod.toml` as written: the nodes and limits it declares
    /// (`[[permissions.declare]]`, `[[limits]]`) go in its declarations, where the
    /// engine reads them [TIER-2 A2]. None declares nothing.
    pub manifest: Option<&'a str>,
    /// The mod's amount types (`pub amount Coins`), by index.
    pub amounts: &'a [String],
    /// The amount types of `amounts` that are a dependency's, by index, each with
    /// its mod [X4; rung 13]. The rest are the mod's own.
    pub amount_owners: &'a [(usize, String)],
    /// The dependencies' `pub` components the mod's code calls through the host,
    /// their functions named `<mod>::<Component>.<fn>` [X4; rung 13].
    pub foreign: &'a [ComponentSig],
    /// The mod's functions predicted code in another mod may call, by qualified
    /// name: declared so to the engine [K3; base-lib-4].
    pub predictable: &'a std::collections::BTreeSet<String>,
    /// The host prelude with the mod's own enums after its own.
    pub prelude: &'a HostPrelude,
    /// Where predicted handlers' code makes the effects the engine compares (the
    /// debug section's effect records).
    pub effects: Vec<patina_ir::EffectRecord>,
    /// What each body touches (`patina_sema::access`), by component index and
    /// which body. A body with no entry is taken to touch everything.
    pub access: std::collections::BTreeMap<(usize, BodyRef), patina_sema::access::Access>,
    /// The mod's things are wide (`patina_ir::lower::wide_things`): as its bodies
    /// were lowered.
    pub wide_things: bool,
    /// The holders (by index) whose code reads a setting while it runs: a block
    /// among them reads its kind settings for its runs [B1].
    pub settings_read: std::collections::BTreeSet<usize>,
    /// The components the mod's data lists for a realm's scope, by key
    /// (`game:questbook`; [`patina_sema::data::realm_listed`]) [O8; rung 13].
    pub realm_listed: std::collections::BTreeSet<String>,
    /// Every memory kind's value type, by key (`Assets::memory_types`): how a
    /// creature's memory of a tick or a list is written and read [H6;
    /// creatures-1].
    pub memory_types: std::collections::BTreeMap<String, patina_sema::brains::MemoryType>,
    /// The words the mod's data files write for `text` fields, as the data checker
    /// read them ([`patina_sema::data::DataCheck::texts`]): the mod's catalog's,
    /// since the engine keys words as their writer's [data-text-keys].
    pub data_texts: &'a [patina_sema::data::DataText],
    /// The mod's data files, by path under `data/`: the text its archetypes write
    /// for its components is read from them [data-text-keys].
    pub data: &'a std::collections::BTreeMap<String, String>,
    /// A release of the mod declared [`tasks::PLAYER_FRAME`]'s wait site (its
    /// shape ledger's [`tasks::PLAYER_FRAME_ROW`]): this build keeps declaring it,
    /// and keeps reading it off a paused task's stack, so no task a release paused
    /// is lost [B6; the owner's Q36, 2026-12-05].
    pub player_frame_kept: bool,
    /// By component index, each synced optional of a niche an older release saved
    /// by its value alone, which this build declares as the engine's `Option`: the
    /// saved field's name and the var's index. The component's upgrade answers a
    /// saved 0 with `None` ([`upgrade::Upgrade::carries`]) [R9-4].
    pub niche_carries: std::collections::BTreeMap<usize, Vec<(String, usize)>>,
}

/// A linked module: the component and what goes with it.
pub struct Linked {
    pub component: Vec<u8>,
    pub core: Vec<u8>,
    pub declarations: Vec<u8>,
    pub contract_toml: String,
    /// Data files the scripts declare, by path in the mod folder: each amount
    /// type's kind (`data/amount_kinds/coins.ron`).
    pub data_files: Vec<(String, String)>,
    /// The module as PIR, after host lowering (for `--emit pir` and tests).
    pub pir: Module,
    /// The parts declared as sent to players' machines, by local id
    /// ([`decls::part_replicates`]).
    pub replicated_parts: Vec<String>,
    /// The extension points the mod's code extends, for the mod's `[[extends]]`:
    /// `enki:brush` at `^1.1`, with its fuel hint, for a mod with brushes [E1; rung
    /// 16].
    pub extends: Vec<brushes::Extends>,
    /// The module declares [`tasks::PLAYER_FRAME`]'s wait site: a publish records
    /// so in the shape ledger, and every later release keeps declaring it [Q36].
    pub player_frame: bool,
}

/// Each struct's decoder, each trait's skip function, each kind's reads and each
/// record's finder that a function of `m` calls, until none is called that isn't
/// there [Q2; rung 13].
fn data_fns(
    m: &mut Module,
    glue: &Glue<'_>,
    prelude: &patina_sema::HostPrelude,
) -> Result<(), String> {
    loop {
        let have: std::collections::BTreeSet<String> =
            m.functions.iter().map(|f| f.name.clone()).collect();
        let mut wanted: std::collections::BTreeSet<String> = Default::default();
        for f in &m.functions {
            each_inst(&f.body, &mut |i| {
                if let patina_ir::Inst::Call {
                    callee: patina_ir::Callee::Func(n),
                    ..
                } = i
                    && (n.starts_with(patina_ir::DATA_DECODE)
                        || n.starts_with(patina_ir::DATA_ALL)
                        || n.starts_with(patina_ir::DATA_REVISION)
                        || n.starts_with(patina_ir::DATA_OFFER)
                        || n.starts_with(world::DATA_FIND)
                        || n.starts_with(codec::DATA_SKIP)
                        || n.starts_with(codec::DATA_BYTES)
                        || n.starts_with(patina_ir::DATA_CALL_STRUCT)
                        || n == patina_ir::DATA_CALL_SCRIPT
                        || n == data_time::READ
                        || n == data_time::WRITE
                        || n.starts_with(patina_ir::TRAIT_NAMES))
                    && !have.contains(n)
                {
                    wanted.insert(n.clone());
                }
            });
        }
        if wanted.is_empty() {
            break;
        }
        for n in wanted {
            if n == data_time::READ {
                // A data file's time, read from its text [R8-5].
                let f = data_time::read_fn(m);
                m.functions.push(f);
            } else if n == data_time::WRITE {
                m.functions.push(data_time::write_fn());
            } else if n == patina_ir::DATA_CALL_SCRIPT {
                // A `Script` another mod's data names, called through the host [Q1;
                // the owner's decision, 2026-12-05].
                let f = glue.data_call_script_fn(m)?;
                m.functions.push(f);
            } else if let Some(k) = n.strip_prefix(patina_ir::DATA_ALL) {
                let k: usize = k.parse().map_err(|_| format!("`{n}` names no kind"))?;
                let kind = prelude
                    .data_kinds
                    .get(k)
                    .ok_or_else(|| format!("`{n}` names no kind"))?;
                let f = glue.data_all_fn(m, k, &kind.registry, prelude, None)?;
                // Ids made full, when the kind's records have any to make.
                if calls(&f.body, world::FULL_ID) && m.function(world::FULL_ID).is_none() {
                    m.functions.push(world::full_id_fn());
                }
                m.functions.push(f);
            } else if let Some(k) = n.strip_prefix(patina_ir::DATA_REVISION) {
                let k: usize = k.parse().map_err(|_| format!("`{n}` names no kind"))?;
                let kind = prelude
                    .data_kinds
                    .get(k)
                    .ok_or_else(|| format!("`{n}` names no kind"))?;
                let f = glue.data_revision_fn(m, k, &kind.registry)?;
                m.functions.push(f);
            } else if let Some(sname) = n.strip_prefix(world::DATA_FIND) {
                m.functions.push(world::data_find_fn(prelude, sname)?);
            } else if let Some(sname) = n.strip_prefix(patina_ir::DATA_DECODE) {
                let s = prelude
                    .structs
                    .iter()
                    .find(|s| s.name == sname)
                    .ok_or_else(|| format!("no struct `{sname}` to decode"))?;
                m.functions.push(codec::data_decoder(sname, s.ty));
            } else if let Some(t) = n.strip_prefix(patina_ir::TRAIT_NAMES) {
                let t: u16 = t.parse().map_err(|_| format!("`{n}` names no trait"))?;
                let f = codec::trait_names_fn(t, prelude, m);
                m.functions.push(f);
            } else if let Some(t) = n.strip_prefix(codec::DATA_SKIP) {
                let t: u16 = t.parse().map_err(|_| format!("`{n}` names no trait"))?;
                let offers = patina_ir::lower::trait_offers(prelude, t);
                let f = codec::data_skipper(t, &offers, glue.delimited(), m);
                m.functions.push(f);
            } else if let Some(t) = n.strip_prefix(codec::DATA_BYTES) {
                let t: u16 = t.parse().map_err(|_| format!("`{n}` names no trait"))?;
                let offers = patina_ir::lower::trait_offers(prelude, t);
                m.functions.push(codec::data_bytes_fn(t, &offers));
            } else if let Some(t) = n.strip_prefix(patina_ir::DATA_OFFER) {
                let t: u16 = t.parse().map_err(|_| format!("`{n}` names no trait"))?;
                let offers = patina_ir::lower::trait_offers(prelude, t);
                let f = codec::data_offer_fn(t, &offers, m);
                m.functions.push(f);
            } else if let Some(tm) = n.strip_prefix(patina_ir::DATA_CALL_STRUCT) {
                // Another mod's struct in a trait value, called through the host
                // [Q2, K5; trait-remainders].
                let (t, method) = tm
                    .split_once('.')
                    .and_then(|(t, k)| Some((t.parse::<u16>().ok()?, k.parse::<usize>().ok()?)))
                    .ok_or_else(|| format!("`{n}` names no trait function"))?;
                let f = glue.data_call_struct_fn(m, prelude, t, method)?;
                m.functions.push(f);
                if glue.delimited() && m.function(xcalls::XCALL_STRUCT).is_none() {
                    let f = glue.xcall_struct_fn(m)?;
                    m.functions.push(f);
                }
            }
        }
    }
    Ok(())
}

/// The components a run on component `c` reaches: itself, then what it needs, and
/// what those need.
fn reach(components: &[ComponentSig], c: usize) -> Vec<usize> {
    patina_sema::access::reach(components, c)
}

/// What a run of a mod with maps is told when it needs more memory than a run may
/// have.
pub const OUT_OF_MEMORY: &str = "this run needs more memory than a run may have: its maps hold too much to read and write in one run";
/// [`OUT_OF_MEMORY`], in a mod with no map.
pub const OUT_OF_MEMORY_PLAIN: &str = "this run needs more memory than a run may have";

/// Each trap in `body` says `said` first ([`glue_ext::FAIL_HERE`]).
fn say_at_traps(body: &mut Vec<patina_ir::Inst>, said: &(patina_ir::Operand, patina_ir::Operand)) {
    use patina_ir::Inst;
    let mut out = Vec::with_capacity(body.len() + 1);
    for mut inst in std::mem::take(body) {
        match &mut inst {
            Inst::If {
                then, otherwise, ..
            } => {
                say_at_traps(then, said);
                say_at_traps(otherwise, said);
            }
            Inst::Trap => out.push(Inst::Call {
                callee: patina_ir::Callee::Func(glue_ext::FAIL_HERE.into()),
                args: vec![said.0.clone(), said.1.clone()],
                results: vec![],
            }),
            _ => {}
        }
        out.push(inst);
    }
    *body = out;
}

/// Every instruction of a body, the nested ones too, without recursion: generated
/// code nests about 770 deep at the parser's limit, and a walk should not cost
/// stack by how deep code nests.
/// Whether code of `m` starts (`start`) the function whose paused calls are
/// numbered `fid`.
fn starts(m: &Module, fid: u32) -> bool {
    m.functions.iter().any(|f| {
        let mut found = false;
        each_inst(&f.body, &mut |i| {
            if let patina_ir::Inst::Call {
                callee: patina_ir::Callee::Func(name),
                args,
                ..
            } = i
                && name == patina_ir::lower::SPAWN
                && args.get(2) == Some(&patina_ir::Operand::I32(fid as i32))
            {
                found = true;
            }
        });
        found
    })
}

pub(crate) fn each_inst<'a>(
    body: &'a [patina_ir::Inst],
    visit: &mut dyn FnMut(&'a patina_ir::Inst),
) {
    let mut stack = vec![body.iter()];
    while let Some(top) = stack.last_mut() {
        let Some(i) = top.next() else {
            stack.pop();
            continue;
        };
        visit(i);
        match i {
            patina_ir::Inst::Block(b) | patina_ir::Inst::Loop(b) => stack.push(b.iter()),
            patina_ir::Inst::If {
                then, otherwise, ..
            } => {
                stack.push(otherwise.iter());
                stack.push(then.iter());
            }
            _ => {}
        }
    }
}

/// Where a body's first statement is.
fn first_pos(body: &[patina_ir::Inst]) -> Option<patina_ir::SrcPos> {
    let mut at = None;
    each_inst(body, &mut |i| {
        if let (patina_ir::Inst::Pos(p), None) = (i, at) {
            at = Some(*p);
        }
    });
    at
}

/// Whether a body calls function `name`.
pub(crate) fn calls(body: &[patina_ir::Inst], name: &str) -> bool {
    let mut found = false;
    each_inst(body, &mut |i| {
        if let patina_ir::Inst::Call {
            callee: patina_ir::Callee::Func(n),
            ..
        } = i
        {
            found |= n == name;
        }
    });
    found
}

/// Every function whose name starts with `prefix` that a body calls.
pub(crate) fn calls_with_prefix(
    body: &[patina_ir::Inst],
    prefix: &str,
    found: &mut std::collections::BTreeSet<String>,
) {
    each_inst(body, &mut |i| {
        if let patina_ir::Inst::Call {
            callee: patina_ir::Callee::Func(name),
            ..
        } = i
            && name.starts_with(prefix)
        {
            found.insert(name.clone());
        }
    });
}

/// Every `patina.remote.` function a body calls.
fn remote_calls(body: &[patina_ir::Inst], found: &mut dyn FnMut(&str)) {
    each_inst(body, &mut |i| {
        if let patina_ir::Inst::Call {
            callee: patina_ir::Callee::Func(name),
            ..
        } = i
            && name.starts_with("patina.remote.")
        {
            found(name)
        }
    });
}

/// The text the mod's archetype files (`data/archetypes/*.ron`, an entry or a patch)
/// write for a `text` setting or var of a component whose keys the mod knows, its
/// own or a dependency's (`"game:sign--settings": (label: "Welcome")`), with where:
/// words the mod's files hold are its catalog's, as the engine keys them at load
/// [data-text-keys E2].
fn archetype_texts(input: &LinkInput<'_>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let archetypes = input
        .data
        .iter()
        .filter(|(p, _)| p.starts_with("archetypes/") && p.ends_with(".ron"));
    for (path, text) in archetypes {
        let toks = ron::tokens(text);
        for (key, fields) in ron::component_strings(&toks) {
            let Some((ns, local)) = key.split_once(':') else {
                continue;
            };
            for c in input.components.iter().chain(input.foreign) {
                let owner = c
                    .foreign
                    .as_deref()
                    .map_or(input.key_ns, |m| input.prelude.key_ns(m));
                if owner != ns {
                    continue;
                }
                for part in decls::parts(c).iter().filter(|p| p.local_id == local) {
                    for &i in &part.vars {
                        let (name, ty, _) = part.member(c, i);
                        if ty.inner().unwrap_or(ty) != patina_sema::Ty::Text {
                            continue;
                        }
                        for (_, tok) in fields.iter().filter(|(f, _)| *f == name) {
                            let line = 1 + text.as_bytes()[..tok.start.min(text.len())]
                                .iter()
                                .filter(|b| **b == b'\n')
                                .count();
                            out.push((
                                tok.text().unwrap_or_default().to_string(),
                                format!("data/{path}, line {line}"),
                            ));
                        }
                    }
                }
            }
        }
    }
    out
}

/// The event a server press's relay raises and its handler hears, as the
/// component's own: `frost_nova.press.frostcraft.nova` (an event's name holds no
/// `:`, which separates the mod from it).
fn relay_event(c: &ComponentSig, h: &patina_sema::items::HandlerSig) -> String {
    format!(
        "{}.{}.{}",
        decls::snake(&c.name),
        h.event,
        h.action
            .as_deref()
            .unwrap_or_default()
            .replace([':', '/'], ".")
    )
}

impl Backend {
    /// The mod's catalog of text for each reader [C11; screens-text-1]: one message
    /// for each text the mod writes, keyed by its words, in the engine's message
    /// syntax, at `locales/en/patina-text.ftl`, each with where it is written. None
    /// for a mod with no text. Its words are:
    /// - every template its bodies make, and every text var's and setting's
    ///   starting words;
    /// - the words its data files write for `text` fields, and its schema's defaults
    ///   of them, and the text its archetypes write for its components: the engine
    ///   keys words in data as their writer's, the mod whose file holds them
    ///   [data-text-keys].
    fn catalog(&self, input: &LinkInput<'_>) -> Option<(String, String)> {
        let form = self.text_form(input.mod_id)?;
        let mut entries: std::collections::BTreeMap<String, (String, String)> =
            std::collections::BTreeMap::new();
        for (_, _, lowered) in &input.bodies {
            for (key, words, line) in &lowered.texts {
                entries.entry(key.clone()).or_insert_with(|| {
                    (words.clone(), format!("{}, line {line}", lowered.label.0))
                });
            }
        }
        let mut words_at = |words: &str, at: String| {
            if words.is_empty() {
                return;
            }
            let t = patina_ir::text::Template::words(words);
            entries
                .entry(t.key(&form.prefix))
                .or_insert_with(|| (t.fluent(), at));
        };
        for c in input.components.iter().filter(|c| c.foreign.is_none()) {
            let inits = c
                .vars
                .iter()
                .map(|v| (&v.name, v.ty, &v.init))
                .chain(c.settings.iter().map(|s| (&s.name, s.ty, &s.init)));
            for (name, ty, init) in inits {
                let patina_sema::Const::Str(words) = init else {
                    continue;
                };
                if ty.inner().unwrap_or(ty) == patina_sema::Ty::Text {
                    words_at(words, format!("{}.{name}", c.name));
                }
            }
        }
        for t in input.data_texts {
            words_at(&t.words, format!("{}, line {}", t.file, t.line));
        }
        for (field, words) in data_kinds::text_defaults(input.prelude) {
            words_at(&words, field);
        }
        for (words, at) in archetype_texts(input) {
            words_at(&words, at);
        }
        if entries.is_empty() {
            return None;
        }
        let mut out = String::from(
            "# Generated by patina from the mod's text: one message for each text its scripts\n\
             # write, keyed by its words. A translation is a file of these keys in\n\
             # locales/<language>/ beside this folder's; where it has no key, a player reads\n\
             # these words.\n",
        );
        let ns = format!("{}.", input.mod_id);
        for (key, (words, at)) in entries {
            let id = key.strip_prefix(&ns).unwrap_or(&key).replace('.', "-");
            out.push_str(&format!("\n# {at}\n{id} = {words}\n"));
        }
        Some(("locales/en/patina-text.ftl".into(), out))
    }

    /// How text is made for each reader by mod `mod_id` [C11; screens-text-1]: a
    /// literal's key is `<mod_id>.text.t<hash>`, the verbatim message is the
    /// engine's `engine.plain`, and each argument kind is the engine's `LocArg`
    /// case. `None` when the host has no `LocArg`.
    ///
    /// A key's first segment is the mod's **id**, not its key namespace: it names
    /// the catalog the engine reads the message from, and the engine keeps one per
    /// mod (a base pack's `base` names none) [data-text-keys].
    pub fn text_form(&self, mod_id: &str) -> Option<patina_ir::text::TextForm> {
        text_form_of(
            &self.bundle,
            &self.resolved.plain_key,
            mod_id,
            self.prelude.asset_type("action"),
        )
    }

    /// Whether `h` is a press or a release that is plain server code: one with
    /// no `predicted`, of a component that isn't client code (whose presses are
    /// this machine's own [P1, P6; client-team, E2]).
    fn server_press(
        &self,
        c: &patina_sema::items::ComponentSig,
        h: &patina_sema::items::HandlerSig,
    ) -> bool {
        c.client.is_none()
            && h.predicted.is_none()
            && h.action.is_some()
            && h.script.is_none()
            && (Some(h.event_id) == self.resolved.press_event
                || Some(h.event_id) == self.resolved.release_event)
    }

    /// Whether the engine reads a declared function's callers (`internal_fns`,
    /// declarations v18): then an `internal fn` is declared with its own mod as its
    /// only caller.
    pub fn reads_callers(&self) -> bool {
        self.bundle.description.features.get("internal_fns") == Some(&true)
            && self
                .bundle
                .schemas
                .fields("FunctionDecl")
                .is_ok_and(|fields| fields.iter().any(|f| f.name == "callers"))
    }

    /// The glue that turns an asset setting of type `ty` back into its key, when
    /// the host keeps that asset type in a registry.
    fn asset_glue(&self, ty: Ty) -> Option<String> {
        let Ty::Host(h) = ty else { return None };
        if h.repr != patina_sema::Repr::Asset {
            return None;
        }
        let kind = self.prelude.types.get(h.id as usize)?.asset_kind.clone()?;
        let registry = self.resolved.asset_registries.get(&kind)?;
        Some(glue_ext::asset_key_name(registry))
    }

    /// The glue of host type `id` when the host keeps it in a registry
    /// ([`Self::asset_glue`]): its settings are kept as dense ids until code reads
    /// them (criterion 4's C05).
    fn kept_asset_glue(&self, id: u16) -> Option<String> {
        let t = self.prelude.types.get(id as usize)?;
        self.asset_glue(Ty::Host(patina_sema::ty::HostTy { id, repr: t.repr }))
    }

    /// The host types whose settings are kept as their dense ids until code reads
    /// them, for lowering ([`patina_ir::lower::Names::kept_assets`], criterion 4's
    /// C05).
    pub fn kept_asset_types(&self) -> std::collections::BTreeSet<u16> {
        (0..self.prelude.types.len() as u16)
            .filter(|&id| self.kept_asset_glue(id).is_some())
            .collect()
    }

    /// Whether `ty` is an asset type whose key only the server can resolve, or a
    /// list of one.
    fn server_asset(&self, ty: Ty) -> bool {
        let Ty::Host(h) = ty.item().unwrap_or(ty) else {
            return false;
        };
        if h.repr != patina_sema::Repr::Asset {
            return false;
        }
        self.prelude
            .types
            .get(h.id as usize)
            .and_then(|t| t.asset_kind.as_ref())
            .is_some_and(|kind| {
                self.resolved.asset_registries.contains_key(kind)
                    && self.resolved.server_assets.contains(kind)
            })
    }

    /// Whether the module submits entity ops: then its handler system logs the
    /// ones the apply pass refused.
    fn uses_entity_ops(&self, m: &Module) -> bool {
        fn any(body: &[patina_ir::Inst], ids: &[patina_host::BindingId]) -> bool {
            let mut found = false;
            each_inst(body, &mut |i| {
                if let patina_ir::Inst::HostCall { binding, .. } = i {
                    found |= ids.contains(binding);
                }
            });
            found
        }
        let ids: Vec<patina_host::BindingId> = self
            .resolved
            .lowerings
            .iter()
            .filter(|(_, l)| {
                matches!(
                    l,
                    bindings::Lowering::TurnPart { .. }
                        | bindings::Lowering::Despawn { .. }
                        | bindings::Lowering::Gameplay(_)
                        | bindings::Lowering::Creature(crate::creature::Member::Face)
                )
            })
            .map(|(id, _)| *id)
            .collect();
        m.functions.iter().any(|f| any(&f.body, &ids))
    }

    /// Manifold's backend over `bundle`. The parts a host bundle may leave out are
    /// Manifold's to require: its payload schemas (`contract.json`), its signature
    /// list (`signatures.txt`) and its brain hook tables.
    pub fn new(bundle: HostBundle) -> Result<Self, String> {
        if bundle.schemas.payloads.is_empty() {
            return Err("this engine's host bundle has no payload schemas (`contract.json`): Manifold's backend encodes every payload from them".into());
        }
        if bundle.signatures.is_empty() {
            return Err("this engine's host bundle has no signature list (`signatures.txt`): Manifold's backend declares every host call by it".into());
        }
        let hooks = bundle.description.brain_hooks.clone().ok_or(
            "this engine's host description lists no brain hook tables (`exports.brain_hooks`: E10, E12)",
        )?;
        let mut prelude = bindings::prelude(&hooks.fail_codes);
        let resolved = bindings::resolve(&bundle, &prelude)?;
        // The engine translates text on each reader's machine: a text value is its
        // message (`LocalizedText`) [C11; screens-text-1].
        prelude.text_per_reader = bundle.schemas.variant("LocArg", "Str").is_ok();
        // What predicted code may do with each binding [P3].
        for (id, p) in &resolved.predicted {
            prelude.set_predicted(*id, *p);
        }
        // What code that computes only may call [H3], and what is named but not
        // built yet.
        for (id, r) in &resolved.reads {
            prelude.set_reads(*id, *r);
        }
        for id in &resolved.pending {
            prelude.set_pending(*id);
        }
        // What client code may call [P6; rung 14].
        for (id, c) in &resolved.client {
            prelude.set_client(*id, *c);
        }
        // And which asset settings it may read outside `server { }`, when the host
        // says: a host that says nothing gets no new rule.
        if resolved.assets_told {
            prelude.server_assets = resolved.server_assets.clone();
        }
        let mut resolve = bundle.wit.resolve()?;
        let pkg = resolve
            .push_source("patina-guest.wit", &guest_world(&resolved.version))
            .map_err(|e| format!("the guest world: {e:#}"))?;
        let world = resolve
            .select_world(&[pkg], Some("guest"))
            .map_err(|e| format!("the guest world: {e:#}"))?;
        let world_calls = resolve
            .select_world(&[pkg], Some("guest-calls"))
            .map_err(|e| format!("the guest world: {e:#}"))?;
        let blocks_pkg = resolve
            .push_source(
                "patina-guest-blocks.wit",
                &block_calls_world(&resolved.version),
            )
            .map_err(|e| format!("the guest world for block calls: {e:#}"))?;
        let world_block_calls = resolve
            .select_world(&[blocks_pkg], Some("guest-block-calls"))
            .map_err(|e| format!("the guest world for block calls: {e:#}"))?;
        let quiet_pkg = resolve
            .push_source(
                "patina-no-systems.wit",
                &without_systems_worlds(&resolved.version),
            )
            .map_err(|e| format!("the guest worlds without systems: {e:#}"))?;
        let quiet = |name: &str| {
            resolve
                .select_world(&[quiet_pkg], Some(name))
                .map_err(|e| format!("the guest worlds without systems: {e:#}"))
        };
        let without_systems = Worlds {
            plain: quiet("guest")?,
            calls: quiet("guest-calls")?,
            block_calls: quiet("guest-block-calls")?,
            item_calls: quiet("guest-block-calls")?,
        };
        let brushes_pkg = resolve
            .push_source("patina-guest-brushes.wit", &brush_worlds(&resolved.version))
            .map_err(|e| format!("the guest worlds for brushes: {e:#}"))?;
        let brush = |name: &str| {
            resolve
                .select_world(&[brushes_pkg], Some(name))
                .map_err(|e| format!("the guest worlds for brushes: {e:#}"))
        };
        let brushes = Worlds {
            plain: brush("guest-brushes")?,
            calls: brush("guest-calls-brushes")?,
            block_calls: brush("guest-block-calls-brushes")?,
            item_calls: brush("guest-block-calls-brushes")?,
        };
        let brushes_without_systems = Worlds {
            plain: brush("guest-brushes-no-systems")?,
            calls: brush("guest-calls-brushes-no-systems")?,
            block_calls: brush("guest-block-calls-brushes-no-systems")?,
            item_calls: brush("guest-block-calls-brushes-no-systems")?,
        };
        // Items that offer a trait [items-1, R12.5]: their own package, on an
        // engine that has them.
        let mut world_item_calls = world_block_calls;
        let (mut without_systems, mut brushes, mut brushes_without_systems) =
            (without_systems, brushes, brushes_without_systems);
        if resolved.item_offers {
            let items_pkg = resolve
                .push_source(
                    "patina-guest-items.wit",
                    &item_calls_worlds(&resolved.version),
                )
                .map_err(|e| format!("the guest worlds for item calls: {e:#}"))?;
            let item = |name: &str| {
                resolve
                    .select_world(&[items_pkg], Some(name))
                    .map_err(|e| format!("the guest worlds for item calls: {e:#}"))
            };
            world_item_calls = item("guest-item-calls")?;
            without_systems.item_calls = item("guest-item-calls-no-systems")?;
            brushes.item_calls = item("guest-item-calls-brushes")?;
            brushes_without_systems.item_calls = item("guest-item-calls-brushes-no-systems")?;
        }
        Ok(Backend {
            bundle,
            resolve,
            world,
            world_calls,
            world_block_calls,
            world_item_calls,
            without_systems,
            brushes,
            brushes_without_systems,
            prelude,
            resolved,
            slots: brain_defs::Slots::of(&hooks),
            hooks,
        })
    }

    /// What the checker sees: the host prelude.
    pub fn prelude(&self) -> HostPrelude {
        self.prelude.clone()
    }

    pub fn link(&self, input: &LinkInput<'_>) -> Result<Linked, String> {
        patina_ir::lower::with_thing_width(input.wide_things, || self.link_in(input))
    }

    fn link_in(&self, input: &LinkInput<'_>) -> Result<Linked, String> {
        // No two things under one engine key (the checker says so first, with a
        // place; this holds whatever reaches the backend).
        let motions: Vec<String> = input
            .prelude
            .host_trait("Motion")
            .map(usize::from)
            .map(|t| {
                input
                    .prelude
                    .structs
                    .iter()
                    // A dependency's motion is its own to declare, whatever the mod
                    // holds it as (`base_player.Tether`) [P4; X1].
                    .filter(|s| {
                        s.traits.contains(&(t as u16)) && !input.prelude.is_foreign(&s.name)
                    })
                    .map(|s| s.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        decls::distinct_keys(input.components, input.amounts, &motions)?;
        let mut m = Module::new();
        m.files = input.files.clone();
        m.effects = input.effects.clone();
        m.functions.extend(runtime::functions());
        m.functions.push(codec::varint_read());
        m.functions.push(codec::varint_write());

        let bundle_global = m.global(0);
        let pred_global = m.global(0);
        let mut glue = Glue::new(
            &self.bundle,
            &self.resolve,
            &self.resolved,
            input.mod_id,
            bundle_global,
            input.amounts.to_vec(),
        );
        glue.pred_global = pred_global;
        glue.key_ns = input.key_ns;
        glue.key_namespaces = input.prelude.key_namespaces.clone();
        glue.foreign_types = input
            .foreign
            .iter()
            .filter(|c| c.is_component())
            .map(|c| {
                let module = c.foreign.as_deref().unwrap_or_default();
                let ns = input.prelude.key_ns(module);
                (c.name.clone(), xcalls::component_type(ns, &c.name))
            })
            .collect();
        glue.settings_read = input.settings_read.clone();
        glue.memory_types = input.memory_types.clone();
        // The events a brain hears, by the names its files write [H6].
        for c in input.components {
            for (ei, written) in &c.brain_events {
                glue.brain_events
                    .entry((c.name.clone(), c.events[*ei].name.clone()))
                    .or_default()
                    .push(written.clone());
            }
        }
        // The events of traits other mods can name, raised by the components that
        // offer them, on an engine that carries them [X3; crossmod-1 E1].
        if self.bundle.description.features.get("trait_events") == Some(&true) {
            for c in input.components.iter().filter(|c| c.is_component()) {
                let offer = type_id(&format!("{}:{}", input.key_ns, decls::snake(&c.name)));
                for &(t, _) in &c.offers {
                    if !offers::crosses(input.prelude, t) {
                        continue;
                    }
                    for ev in &input.prelude.traits[t as usize].events {
                        glue.trait_raises
                            .entry((c.name.clone(), ev.name.clone()))
                            .or_default()
                            .push((offer, offers::trait_key(input.prelude, t)));
                    }
                }
            }
        }
        glue.case_sums = input.prelude.case_sums.clone();
        glue.amount_owners = input.amount_owners.to_vec();
        // The mod's events that carry a value whose case sums [rung 13, E4].
        // The events marked `sync` [C9].
        glue.synced = input
            .components
            .iter()
            .filter(|c| !c.is_block())
            .flat_map(|c| {
                c.events
                    .iter()
                    .filter(|e| e.synced.is_some())
                    .map(move |e| (c.name.clone(), e.name.clone()))
            })
            .collect();
        // The events whose raises may sum: the mod's own, and its dependencies'
        // (keyed in their namespaces), whose handlers here hear summed raises too
        // (`realm.happened` of base's stream) [base-lib-4].
        glue.summed_keys = input
            .components
            .iter()
            .map(|c| (c, input.key_ns))
            .chain(input.foreign.iter().filter(|c| c.is_component()).map(|c| {
                let ns = c
                    .foreign
                    .as_deref()
                    .map_or(input.key_ns, |m| input.prelude.key_ns(m));
                (c, ns)
            }))
            .flat_map(|(c, ns)| {
                c.events
                    .iter()
                    .filter(|e| e.params.iter().any(|(_, t)| input.prelude.sums(*t)))
                    .map(move |e| format!("{ns}:{}.{}", decls::snake(&c.name), e.name))
            })
            .collect();
        glue.blocks = input
            .components
            .iter()
            .filter(|c| c.is_block())
            .map(|c| c.name.clone())
            .collect();
        // A mod with timers (`on every`): what its timer system and its timers'
        // code share. A mod with none has none of it.
        if input
            .components
            .iter()
            .any(|c| !c.is_block() && c.fns.iter().any(|f| f.timer.is_some()))
        {
            glue.timers = Some(timers::TimerState::new(&mut m));
        }
        // The game's frames: its components, which come before any editor code
        // (patina-db). Editor code never runs in the game [E1]: a brush's or a
        // gizmo's frame is its own call's, so it takes no place in the game's frame
        // table, and a mod's game code is the same with editor code or without.
        let game = input
            .components
            .iter()
            .position(|c| c.is_editor())
            .unwrap_or(input.components.len());
        if input.components[game..].iter().any(|c| !c.is_editor()) {
            return Err("a component of the game comes after editor code".into());
        }
        // An item's state is on its stacks, never an entity's part: its frame has
        // no parts of the table's, and its runs read and write it themselves
        // [items-1].
        let frames: Vec<Frame<'_>> = input.components[..game]
            .iter()
            .map(|c| Frame {
                component: c,
                parts: if c.is_item() { Vec::new() } else { parts(c) },
                layout: frame::layout(c),
            })
            .collect();
        let mut labels = std::collections::BTreeMap::new();
        for (ci, body, lowered) in &input.bodies {
            let label = m.add_lowered(lowered);
            labels.insert((*ci, *body), label);
        }
        // Each component's handlers of each event: the one for players and the one
        // for anything.
        let mut dispatches: Vec<UseDispatch<'_>> = Vec::new();
        for (ci, c) in input.components.iter().enumerate() {
            // A block's handlers are heard by the block system (below); a brush's
            // stroke is its extender's call, never the engine's event [rung 16].
            // Client code's handlers are heard on players' machines (below) [C9].
            if c.is_block() || c.is_editor() || c.client.is_some() || c.is_item() {
                continue;
            }
            for (hi, h) in c.handlers.iter().enumerate() {
                let event = match &h.script {
                    // A trait's event, keyed under the trait [crossmod-1 E1].
                    Some((owner, ev))
                        if let Some(name) = patina_sema::items::owner_trait(owner) =>
                    {
                        if self.bundle.description.features.get("trait_events") != Some(&true) {
                            return Err(format!(
                                "this engine carries no trait's event to another mod (`trait_events`, crossmod-1 E1): `on {name}.{ev}` isn't built against it"
                            ));
                        }
                        let t = input
                            .prelude
                            .traits
                            .iter()
                            .position(|x| x.name == name)
                            .ok_or_else(|| format!("`on {name}.{ev}` names no trait"))?;
                        DispatchEvent::Trait(format!(
                            "{}.{ev}",
                            offers::trait_key(input.prelude, t as u16)
                        ))
                    }
                    Some((comp, ev)) => {
                        // A dependency's event is keyed in its namespace [K2b].
                        let ns = input
                            .foreign
                            .iter()
                            .find(|f| f.name == *comp)
                            .and_then(|f| f.foreign.as_deref())
                            .map_or(input.key_ns, |m| input.prelude.key_ns(m));
                        let key = format!("{ns}:{}.{ev}", decls::snake(comp));
                        match h.source {
                            Some(setting) => DispatchEvent::From(key, setting),
                            None => DispatchEvent::Script(key),
                        }
                    }
                    // A timer hears no event: the engine's timer for it runs its
                    // code [T5]. A request is heard on its own path [A7].
                    None if h.every.is_some() || h.request.is_some() => continue,
                    None if self.resolved.arrived.map(|a| a.0) == Some(h.event_id) => {
                        DispatchEvent::Arrived
                    }
                    None if let Some((vital, ..)) = self
                        .resolved
                        .vitals_events
                        .iter()
                        .find(|v| v.1 == h.event_id) =>
                    {
                        DispatchEvent::Vital(*vital)
                    }
                    None if h.event_id == self.resolved.use_event => DispatchEvent::Use,
                    None if self.resolved.touch_event.map(|t| t.0) == Some(h.event_id) => {
                        DispatchEvent::Touch
                    }
                    None if self.resolved.given_event.map(|g| g.0) == Some(h.event_id) => {
                        DispatchEvent::Given
                    }
                    None if self.resolved.picked_up_event.map(|g| g.0) == Some(h.event_id) => {
                        DispatchEvent::PickedUp
                    }
                    None if self.resolved.killed_event.map(|g| g.0) == Some(h.event_id) => {
                        DispatchEvent::Killed
                    }
                    None if self.resolved.crafted_event.map(|g| g.0) == Some(h.event_id) => {
                        DispatchEvent::Crafted
                    }
                    None if self.resolved.block_placed_event.map(|g| g.0) == Some(h.event_id) => {
                        DispatchEvent::BlockPlaced
                    }
                    None if self.resolved.block_broken_event.map(|g| g.0) == Some(h.event_id) => {
                        DispatchEvent::BlockBroken
                    }
                    None if self.resolved.zone_entered_event.map(|g| g.0) == Some(h.event_id) => {
                        DispatchEvent::ZoneEntered
                    }
                    None if self.resolved.zone_left_event.map(|g| g.0) == Some(h.event_id) => {
                        DispatchEvent::ZoneLeft
                    }
                    None if self.resolved.settings_changed_event.map(|g| g.0)
                        == Some(h.event_id) =>
                    {
                        DispatchEvent::SettingsChanged
                    }
                    None if self.resolved.activity_changed_event.map(|g| g.0)
                        == Some(h.event_id) =>
                    {
                        DispatchEvent::ActivityChanged
                    }
                    None if self.resolved.target_changed_event.map(|g| g.0) == Some(h.event_id) => {
                        DispatchEvent::TargetChanged
                    }
                    // The entity came back: its component's catch-up [B5;
                    // catchup-countdown].
                    None if self.resolved.component_catch_up.map(|g| g.0) == Some(h.event_id) => {
                        DispatchEvent::CatchUp
                    }
                    None if input.prelude.event("catch_up").map(|e| e.id) == Some(h.event_id) => {
                        return Err(format!(
                            "this engine has no component catch-ups (`component_catch_ups`): `{}`'s `on catch_up` isn't built against it",
                            c.name
                        ));
                    }
                    // A press without `predicted` is server code: its handler
                    // hears the event its relay raises (below).
                    None if self.server_press(c, h) => {
                        DispatchEvent::Script(format!("{}:{}", input.key_ns, relay_event(c, h)))
                    }
                    None => continue,
                };
                let Some(label) = labels.get(&(ci, BodyRef::Handler(hi))) else {
                    continue;
                };
                let at = match dispatches
                    .iter()
                    .position(|d| d.component == ci && d.event == event)
                {
                    Some(i) => i,
                    None => {
                        dispatches.push(UseDispatch {
                            component: ci,
                            event: event.clone(),
                            player: None,
                            other: None,
                            reach: reach(input.components, ci),
                            pressed: h.script.is_none() && self.server_press(c, h),
                        });
                        dispatches.len() - 1
                    }
                };
                // A gift's giver is its second value: the one a `Player` filters.
                let filter = match event {
                    DispatchEvent::Given => h.params.get(1).and_then(|p| p.filter),
                    _ => h.filter(),
                };
                if filter == Some(Ty::Player) {
                    dispatches[at].player = Some((h, *label));
                } else {
                    dispatches[at].other = Some((h, *label));
                }
            }
        }
        // A list operation's bulk read of one var on each entity, before the calls
        // on other entities are gathered: an entity without the var's part is read
        // through the getter's own entry [lists-seams S7].
        for name in calling::called_with_prefix(&m, "patina.bulk.") {
            let found = input.components.iter().enumerate().find_map(|(ci, c)| {
                let f = c.fns.iter().find(|f| f.qualified == name)?;
                let var = match (f.getter, c.foreign.is_none() && ci < game) {
                    (Some(patina_sema::items::Got::Var(vi)), true) => Some((ci, vi)),
                    _ => None,
                };
                Some((f.ret, var))
            });
            let Some((ty, var)) = found else {
                return Err(format!("a body reads `{name}` in bulk, which is no getter"));
            };
            let (f, shared) = glue.bulk_fn(&mut m, &frames, &name, ty, var)?;
            m.functions.push(f);
            m.functions.extend(shared);
        }
        // Calls on other entities (`player.CoinPurse.earn`) each get an entry.
        let mut remote: Vec<(usize, usize)> = Vec::new();
        for f in &m.functions {
            remote_calls(&f.body, &mut |name| {
                for (ci, c) in input.components.iter().enumerate() {
                    for (fi, func) in c.fns.iter().enumerate() {
                        if patina_ir::remote_entry(&func.qualified) == name
                            && !remote.contains(&(ci, fi))
                        {
                            remote.push((ci, fi));
                        }
                    }
                }
            });
        }
        // Calls through a trait [X3]: one function for each function of a trait the
        // bodies call. A thing whose component is one of the mod's own goes
        // straight to that component's function (an entry of the kind above);
        // any other goes to the host, when the trait is one other mods can offer.
        struct Thunk {
            t: u16,
            method: usize,
            own: Vec<(u64, String)>,
            /// In a mod whose things are wide: its own block types that offer the
            /// trait (other mods can name), each by its offer id, the entry that
            /// runs its function on a cell, and its key.
            own_blocks: Vec<(u64, String, String)>,
            id: Option<u64>,
        }
        let wide = patina_ir::lower::wide_things();
        let part_id =
            |c: &ComponentSig| type_id(&format!("{}:{}", input.key_ns, decls::snake(&c.name)));
        // A loop's calls on each of a list of things, before the trait's entries
        // are gathered: each calls its trait's entry for the mod's own things
        // [lists-seams S6].
        for name in calling::called_with_prefix(&m, "patina.each.") {
            // The trait's name may hold a `.` (`two.Glow`, held by its mod's name),
            // its function's never [X1].
            let found = name.rsplit_once('.').and_then(|(tname, fname)| {
                let t = usize::from(input.prelude.trait_named(tname)?);
                let method = input.prelude.traits[t]
                    .fns
                    .iter()
                    .position(|f| f.name == fname)?;
                Some((t as u16, method, tname, fname))
            });
            let Some((t, method, tname, fname)) = found else {
                return Err(format!(
                    "a body calls `{name}`, which is no trait's function"
                ));
            };
            let own: Vec<u64> = input
                .components
                .iter()
                .filter(|c| {
                    c.is_component()
                        && c.offers.iter().any(|(o, _)| *o == t)
                        && c.func(fname).is_some()
                })
                .map(part_id)
                .collect();
            let id = offers::crosses(input.prelude, t)
                .then(|| offers::method_id(offers::owner(input.prelude, t), tname, fname));
            let f = glue.trait_each_fn(&mut m, input.prelude, t, method, &own, id)?;
            m.functions.push(f);
        }
        let mut thunks: Vec<Thunk> = Vec::new();
        for name in calling::called_with_prefix(&m, "patina.trait.") {
            // The trait's name may hold a `.` (`two.Glow`, held by its mod's name),
            // its function's never [X1].
            let found = name.rsplit_once('.').and_then(|(tname, fname)| {
                let t = usize::from(input.prelude.trait_named(tname)?);
                let method = input.prelude.traits[t]
                    .fns
                    .iter()
                    .position(|f| f.name == fname)?;
                Some((t as u16, method, tname, fname))
            });
            let Some((t, method, tname, fname)) = found else {
                return Err(format!(
                    "a body calls `{name}`, which is no trait's function"
                ));
            };
            let mut own = Vec::new();
            for (ci, c) in input.components.iter().enumerate() {
                if !c.is_component() || !c.offers.iter().any(|(o, _)| *o == t) {
                    continue;
                }
                if let Some((fi, f)) = c.func(fname) {
                    if !remote.contains(&(ci, fi)) {
                        remote.push((ci, fi));
                    }
                    own.push((part_id(c), patina_ir::remote_entry(&f.qualified)));
                }
            }
            let mut own_blocks = Vec::new();
            if wide && offers::crosses(input.prelude, t) {
                for c in input.components.iter().filter(|c| c.is_block()) {
                    if !c.offers.iter().any(|(o, _)| *o == t) {
                        continue;
                    }
                    let key = c
                        .block
                        .as_ref()
                        .and_then(|b| b.def.as_ref())
                        .map(|d| d.key.clone());
                    if let (Some((_, f)), Some(key)) = (c.func(fname), key) {
                        own_blocks.push((
                            blocks::block_offer_id(&key),
                            blocks::block_entry_name(&f.qualified),
                            key,
                        ));
                    }
                }
            }
            let id = offers::crosses(input.prelude, t)
                .then(|| offers::method_id(offers::owner(input.prelude, t), tname, fname));
            thunks.push(Thunk {
                t,
                method,
                own,
                own_blocks,
                id,
            });
        }
        // What a codec says of a value it has no rule for. (Glue's texts come after
        // the scripts' own in the module's data.)
        let unknown = "the engine sent a kind of value this compiler does not know (build the mod against this engine)";
        let unknown = (
            patina_ir::Operand::Data(m.data(unknown.as_bytes().to_vec())),
            patina_ir::Operand::I32(unknown.len() as i32),
        );
        m.functions.push(codec::unknown_fn(unknown));
        // Part codecs for every component: a run may reach any of them (through
        // calls on other entities, too).
        let text = |m: &mut Module, s: &str| {
            (
                patina_ir::Operand::Data(m.data(s.as_bytes().to_vec())),
                patina_ir::Operand::I32(s.len() as i32),
            )
        };
        if frames
            .iter()
            .any(|fr| fr.parts.iter().any(|p| !p.vars.is_empty()))
        {
            let before = text(&mut m, "the engine's bytes for `");
            let after = text(&mut m, "` are shorter than its declared fields");
            m.functions.push(codec::short_fn(before, after));
        }
        // Each part with its codecs' names; then the part a block's cell keeps of a
        // component it needs, when it differs from the component's own (its coins
        // left out, its maps of items or coins last), under names of its own [B3].
        let mut coded: Vec<(&Frame<'_>, decls::Part, String, String)> = Vec::new();
        for fr in &frames {
            for part in &fr.parts {
                coded.push((
                    fr,
                    part.clone(),
                    glue::decode_name(input.key_ns, part),
                    glue::encode_name(input.key_ns, part),
                ));
            }
        }
        for fr in &frames {
            let c = fr.component;
            let needed = input
                .components
                .iter()
                .any(|b| b.is_block() && b.needs.iter().any(|n| n.component == c.name));
            if !needed || c.foreign.is_some() {
                continue;
            }
            if let Some(part) = decls::held_part(c)
                && !decls::held_part_is_own(c, &part)
            {
                let (decode, encode) = blocks::held_codec_names(input.key_ns, &part);
                coded.push((fr, part, decode, encode));
            }
        }
        for (fr, part, decode_name, encode_name) in &coded {
            if part.vars.is_empty() {
                continue;
            }
            let short = part.key(input.key_ns);
            let short = (
                patina_ir::Operand::Data(m.data(short.as_bytes().to_vec())),
                patina_ir::Operand::I32(short.len() as i32),
            );
            let mut decoder = codec::part_decoder(
                decode_name,
                fr.component,
                part,
                &fr.layout,
                &|ty| self.asset_glue(ty),
                short,
                true,
            );
            // A part that holds a map is read whole at every run: its varints
            // are read by the reader with no loop.
            if part
                .vars
                .iter()
                .any(|&i| !part.settings && matches!(fr.component.vars[i].ty, Ty::Map(_)))
            {
                codec::rename_calls(
                    &mut decoder.body,
                    codec::VARINT_READ,
                    codec::VARINT_READ_ROWS,
                );
                glue::add_once(&mut m, codec::varint_read_rows());
            }
            m.functions.push(decoder);
            if !part.settings {
                // A list var's words for a list longer than the engine keeps
                // [lang-core-2]: in a module only when it has one.
                let too_many: Vec<(usize, (patina_ir::Operand, patina_ir::Operand))> = part
                    .vars
                    .iter()
                    .filter(|&&i| matches!(fr.component.vars[i].ty, Ty::List(_)))
                    .map(|&i| {
                        let words = format!(
                            "`{}` holds more than 65,536 items, the most a list kept in a var holds",
                            fr.component.vars[i].name
                        );
                        let len = words.len() as i32;
                        (
                            i,
                            (
                                patina_ir::Operand::Data(m.data(words.into_bytes())),
                                patina_ir::Operand::I32(len),
                            ),
                        )
                    })
                    .collect();
                m.functions.push(codec::part_encoder(
                    encode_name,
                    fr.component,
                    part,
                    &fr.layout,
                    &too_many,
                ));
            }
        }
        // An item's state parts: decoded from its stack's state into its frame, and
        // encoded back, with the same codecs an entity's parts have [items-1].
        let item_frames: Vec<&Frame<'_>> =
            frames.iter().filter(|fr| fr.component.is_item()).collect();
        if item_frames
            .iter()
            .any(|fr| fr.component.vars.iter().any(|_| true))
            && m.function(codec::SHORT).is_none()
        {
            let before = text(&mut m, "the engine's bytes for `");
            let after = text(&mut m, "` are shorter than its declared fields");
            m.functions.push(codec::short_fn(before, after));
        }
        for fr in item_frames {
            for part in item_kinds::item_parts(fr.component) {
                if part.settings || part.vars.is_empty() {
                    continue;
                }
                let short = part.key(input.key_ns);
                let short = (
                    patina_ir::Operand::Data(m.data(short.as_bytes().to_vec())),
                    patina_ir::Operand::I32(short.len() as i32),
                );
                // An item's settings come from its kind's own, not a decoded part.
                let decoder = codec::part_decoder(
                    &glue::decode_name(input.key_ns, &part),
                    fr.component,
                    &part,
                    &fr.layout,
                    &|ty| self.asset_glue(ty),
                    short,
                    false,
                );
                m.functions.push(decoder);
                m.functions.push(codec::part_encoder(
                    &glue::encode_name(input.key_ns, &part),
                    fr.component,
                    &part,
                    &fr.layout,
                    &[],
                ));
            }
        }
        // What a data record holds, decoded where a trait call or a read names it
        // [Q2; rung 13]; again once requests are made, which find records.
        data_fns(&mut m, &glue, input.prelude)?;
        // A var that holds an entity: found again as its part is read.
        if m.functions
            .iter()
            .any(|f| calls(&f.body, patina_ir::lower::task_rt::VAR_FOUND))
        {
            // A var that is sent to players' machines and names an entity: there the
            // engine sends the entity as that machine knows it, with no lasting id.
            let synced = frames.iter().any(|fr| {
                fr.component.vars.iter().any(|v| {
                    v.audience != patina_sema::Audience::Server && decls::names_an_entity(v.ty)
                })
            });
            let fns = glue.var_entity_fns(&mut m, synced)?;
            m.functions.extend(fns);
        }
        // Glue asks this before a call only the server answers.
        m.functions.push(glue.server_side_fn());
        // Every run's frames go through one table (`frames`).
        // The components with a setting only the server can resolve: their settings
        // are read again when a predicted run's `server { }` opens.
        let late_settings: Vec<bool> = frames
            .iter()
            .map(|fr| {
                fr.component
                    .settings
                    .iter()
                    .any(|s| self.server_asset(s.ty))
            })
            .collect();
        // Entered from outside its own run (a call onto another entity, another
        // mod's call of an offered function), a component is loaded by what the
        // function touches: only a mod with such an entry pays for the records
        // that say so.
        glue.part_states = !remote.is_empty()
            || input.components.iter().any(|c| {
                c.is_component()
                    && c.offers
                        .iter()
                        .any(|(t, _)| offers::crosses(input.prelude, *t))
            })
            // A brain's hooks write back only what they may change [H3]; so does
            // a function the host is told of: a `pub fn`, or an `internal fn` where
            // the engine reads its callers.
            || input.components.iter().any(|c| {
                !c.hooks.is_empty()
                    || (c.public
                        && c.fns
                            .iter()
                            .any(|f| f.public || (f.internal && self.reads_callers())))
            });
        // `print`, at each level code writes at, of words and of text for each
        // reader (screens-text-1 E5).
        let mut levels: std::collections::BTreeSet<(bool, u8)> = Default::default();
        for f in &m.functions {
            each_inst(&f.body, &mut |i| {
                if let patina_ir::Inst::Call {
                    callee: patina_ir::Callee::Func(n),
                    ..
                } = i
                {
                    let (text, level) = match n.strip_prefix(patina_ir::PRINT_TEXT) {
                        Some(level) => (true, level),
                        None => match n.strip_prefix(patina_ir::PRINT) {
                            Some(level) => (false, level),
                            None => return,
                        },
                    };
                    if let Ok(level) = level.parse::<u8>() {
                        levels.insert((text, level));
                    }
                }
            });
        }
        for (text, level) in levels {
            let f = if text {
                glue.print_text_fn(&mut m, level)?
            } else {
                glue.print_fn(&mut m, level)?
            };
            m.functions.push(f);
        }
        // Components code adds: each one's parts, inserted with their starting
        // bytes [rung 13].
        let mut added: std::collections::BTreeSet<usize> = Default::default();
        for f in &m.functions {
            each_inst(&f.body, &mut |i| {
                if let patina_ir::Inst::Call {
                    callee: patina_ir::Callee::Func(n),
                    ..
                } = i
                    && let Some(c) = n.strip_prefix(patina_ir::ADD_COMPONENT)
                    && let Ok(c) = c.parse::<usize>()
                {
                    added.insert(c);
                }
            });
        }
        for c in added {
            let comp = &input.components[c];
            let mut parts = Vec::new();
            for p in &frames[c].parts {
                let bytes = decls::default_bytes(
                    comp,
                    p,
                    input.prelude,
                    &self.resolved.asset_registries,
                    self.text_form(input.mod_id).as_ref(),
                    decls::component_words(&self.bundle),
                )?;
                parts.push((type_id(&p.key(input.key_ns)), bytes));
            }
            let f = glue.add_fn(&mut m, c, &parts)?;
            m.functions.push(f);
        }
        for f in glue.frame_fns(&mut m, &frames, &late_settings)? {
            m.functions.push(f);
        }
        glue.logs_refusals = self.uses_entity_ops(&m);
        glue.watches = m
            .functions
            .iter()
            .any(|f| calls(&f.body, patina_ir::lower::task_rt::WATCH));
        // Code that waits for an event [I4c]: on an engine that wakes a task on one.
        glue.events = m
            .functions
            .iter()
            .any(|f| calls(&f.body, patina_ir::lower::task_rt::ON_EVENT));
        // A `pub fn` that waits, which another mod's call waits on: its task's state
        // [crossmod-1 W].
        glue.serves_waits = input.components.iter().any(|c| {
            c.fns
                .iter()
                .any(|f| patina_sema::waiting::answers_from_task(c, f))
        });
        // Code that calls a dependency's function that waits [crossmod-1 W].
        glue.call_waits = m
            .functions
            .iter()
            .any(|f| calls(&f.body, patina_ir::lower::task_rt::ON_SIGNAL));
        if glue.events && !self.resolved.task_event_waits {
            return Err(
                "this engine can't wake a paused call on an event (`task_event_waits`, lang-core-3 E1): code that waits for one isn't built against it"
                    .into(),
            );
        }
        // An area's flat values, for the glue that reads one [TIER-2 A1].
        glue.area = input
            .prelude
            .host_ty("Area")
            .map(patina_ir::lower::flat)
            .unwrap_or_default();
        // Code that waits for a fill [B6; world-fill]: on an engine that fills.
        let edits = |name: &str| m.functions.iter().any(|f| calls(&f.body, name));
        let (fills, replaces, reverts) = (
            edits(patina_ir::lower::FILL),
            edits(patina_ir::lower::REPLACE),
            edits(patina_ir::lower::REVERT),
        );
        glue.fills = fills || replaces || reverts;
        if glue.fills {
            if self.bundle.description.features.get("world_fill") != Some(&true) {
                return Err(
                    "this engine has no fills a script waits for (`world_fill`, blocks-1 E1): `wait world.fill` isn't built against it"
                        .into(),
                );
            }
            let area = input
                .prelude
                .host_ty("Area")
                .map(patina_ir::lower::flat)
                .ok_or("the prelude has no `Area`")?;
            if fills {
                let f = glue.fill_fn(&mut m, &area)?;
                m.functions.push(f);
            }
            if replaces {
                let f = glue.replace_fn(&mut m, &area)?;
                m.functions.push(f);
            }
            if reverts {
                let f = glue.revert_fn(&mut m)?;
                m.functions.push(f);
            }
            m.functions.push(glue.fill_done_fn());
        }
        let own = format!("{}:", input.key_ns);
        glue.realm_listed = input
            .realm_listed
            .iter()
            .filter_map(|k| k.strip_prefix(&own))
            .map(str::to_string)
            .collect();
        // A brush's code calls its own members, over the stroke's data [rung 16].
        let brush_names: Vec<String> = input
            .components
            .iter()
            .filter(|c| c.is_brush() && c.foreign.is_none())
            .map(|c| c.name.clone())
            .collect();
        if !brush_names.is_empty() {
            brushes::lower_members(&mut m, &brush_names, &self.resolved.lowerings)?;
        }
        // A gizmo's code calls its own members too: it runs in the editor's
        // sandbox [E5; rung 18].
        let gizmo_names: Vec<String> = input
            .components
            .iter()
            .filter(|c| c.is_gizmo() && c.foreign.is_none())
            .map(|c| c.name.clone())
            .collect();
        if !gizmo_names.is_empty() {
            gizmos::lower_members(&mut m, &gizmo_names, &self.resolved.lowerings)?;
        }
        // Client code [P6; rung 14]: the shapes' encoders and the sockets its code
        // calls, each only when it does, and its faults returning instead of trapping.
        let client_names: Vec<String> = input
            .components
            .iter()
            .filter(|c| c.client.is_some() && c.foreign.is_none() && c.is_component())
            .map(|c| c.name.clone())
            .collect();
        glue.client_components.replace(client_names.clone());
        glue.block_components.replace(
            input
                .components
                .iter()
                .filter(|c| c.is_block())
                .map(|c| c.name.clone())
                .collect(),
        );
        // The components a block needs that keep items or coins [B3].
        glue.block_cells.replace(
            input
                .components
                .iter()
                .filter(|c| {
                    c.is_component()
                        && c.foreign.is_none()
                        && decls::holds_cells(c)
                        && input
                            .components
                            .iter()
                            .any(|b| b.is_block() && b.needs.iter().any(|n| n.component == c.name))
                })
                .map(|c| c.name.clone())
                .collect(),
        );
        glue.world_screens.replace(
            input
                .prelude
                .screens
                .iter()
                .filter(|(_, about)| about == "world")
                .map(|(k, _)| k.clone())
                .collect(),
        );
        glue.lower_host(&mut m)?;
        // Code that edits as the run's player: its player-caused runs keep them, and
        // its started calls carry them [B6]. So is code that calls another mod's
        // functions, against an engine that carries the player into them: the player
        // follows the call [Q34, Q38]. A mod a release of which kept the player at a
        // paused task's bottom keeps reading it there [Q36].
        glue.acts = blocks::edits_as_player(glue.fills, &m)
            || (carry::engine_carries(&self.bundle.description.features)
                && carry::calls_other_mods(&m, input.prelude, input.foreign))
            || input.player_frame_kept;
        // Whose world `world` is [O8; reach].
        if m.functions.iter().any(|f| calls(&f.body, blocks::HERE_SET)) {
            let f = glue.here_set_fn(&mut m);
            m.functions.push(f);
        }
        // `world.spawn(…, with: Bug(…))` or `with: [Bug(…), Glow(…)]`: a spawn for
        // each list of components and sets of vars a call gives [TIER-2 D6; reach;
        // the owner's decision 7, 2026-12-04].
        let mut spawns_with: std::collections::BTreeSet<String> = Default::default();
        for f in &m.functions {
            each_inst(&f.body, &mut |i| {
                if let patina_ir::Inst::Call {
                    callee: patina_ir::Callee::Func(n),
                    ..
                } = i
                    && world::spawn_with_of(n).is_some()
                {
                    spawns_with.insert(n.clone());
                }
            });
        }
        for n in &spawns_with {
            let Some(groups) = world::spawn_with_of(n) else {
                continue;
            };
            let mut with = Vec::with_capacity(groups.len());
            for (ci, mask) in groups {
                let fr = frames
                    .get(ci)
                    .ok_or("`with:` names a component with no frame (a compiler bug)")?;
                with.push((fr, ci, mask));
            }
            let f = glue.spawn_with_fn(&mut m, &with)?;
            m.functions.push(f);
        }
        // The screen calls the mod makes [C5, P6; items-screens-1].
        for name in screens::GLUE {
            if m.functions.iter().any(|f| calls(&f.body, name)) {
                let f = glue.screen_fn(&mut m, name)?;
                m.functions.push(f);
            }
        }
        // Each shape of analytics event the mod emits, server or client [TIER-2 A4].
        let emitted: std::collections::BTreeSet<String> = m
            .functions
            .iter()
            .flat_map(|f| {
                let mut out = Vec::new();
                each_inst(&f.body, &mut |i| {
                    if let patina_ir::Inst::Call {
                        callee: patina_ir::Callee::Func(n),
                        ..
                    } = i
                        && let Some(desc) = n.strip_prefix(analytics::EMIT)
                    {
                        out.push(desc.to_string());
                    }
                });
                out
            })
            .collect();
        for desc in emitted {
            let f = glue.emit_fn(&mut m, &desc)?;
            m.functions.push(f);
        }
        // The text runtime the mod's text calls: a mod with no text made of values
        // carries none [C11; screens-text-1]. One may call another (`plain` writes a
        // varint), so the ones called are added until none is new.
        if let Some(form) = self.text_form(input.mod_id) {
            loop {
                let wanted: Vec<&str> = patina_ir::text::FUNCTIONS
                    .iter()
                    .copied()
                    .filter(|name| m.function(name).is_none())
                    .filter(|name| m.functions.iter().any(|f| calls(&f.body, name)))
                    .collect();
                if wanted.is_empty() {
                    break;
                }
                for name in wanted {
                    if let Some(f) = patina_ir::text::function(name, &form) {
                        m.functions.push(f);
                    }
                }
            }
        }
        if !client_names.is_empty() {
            let any = |m: &patina_ir::Module, name: &str| {
                m.functions.iter().any(|f| calls(&f.body, name))
            };
            // Each drawing call's encoder, by its ends and its sockets' names
            // (`patina.draw.rope.sa:hand_r`), and the frame's buffer sized for the
            // largest of them.
            let mut asked: std::collections::BTreeSet<String> = Default::default();
            for f in &m.functions {
                each_inst(&f.body, &mut |i| {
                    if let patina_ir::Inst::Call {
                        callee: patina_ir::Callee::Func(n),
                        ..
                    } = i
                        && Glue::encoder_of(n).is_some()
                    {
                        asked.insert(n.clone());
                    }
                });
            }
            // A box's encoder is one, whatever its place [tier 1].
            let boxed = any(&m, client::BOX);
            // A marker's too: three lines' worth of the buffer [tier 1].
            let marked = any(&m, client::MARKER);
            if !asked.is_empty() || boxed || marked {
                let sh = glue.shapes()?;
                let box_size = client::BOX_BYTES + sh.style.len() as i32;
                let line_size = client::LINE_BYTES + sh.style.len() as i32;
                let most = asked
                    .iter()
                    .filter_map(|n| Glue::encoder_of(n))
                    .map(|(base, combo, names)| Glue::shape_size(&sh, base, &combo, &names))
                    .chain(boxed.then_some(box_size))
                    .chain(marked.then_some(line_size))
                    .max()
                    .unwrap_or(0);
                if boxed {
                    let f = glue.box_fn(&mut m, &sh, most)?;
                    m.functions.push(f);
                }
                if marked {
                    let f = glue.marker_fn(&mut m, &sh, most);
                    m.functions.push(f);
                }
                for n in &asked {
                    let Some((base, combo, _)) = Glue::encoder_of(n) else {
                        continue;
                    };
                    let f = if base == client::TEXT {
                        glue.text_fn(&mut m, &sh, n, most)?
                    } else if !combo.contains('s') && !combo.contains('~') {
                        match base {
                            client::ROPE => glue.rope_fn(&mut m, &sh, most),
                            client::LINE => glue.line_fn(&mut m, &sh, most),
                            _ => glue.ring_fn(&mut m, &sh, most),
                        }
                    } else {
                        glue.anchored_fn(&mut m, &sh, n, most)?
                    };
                    m.functions.push(f);
                }
            }
            if any(&m, client::SOCKET) {
                let f = glue.socket_fn(&mut m)?;
                m.functions.push(f);
            }
            if any(&m, client::DRAWN) {
                let f = glue.drawn_fn(&mut m)?;
                m.functions.push(f);
            }
            // What this machine's player may do [TIER-2 A2].
            for p in perms::PermCall::ALL {
                if any(&m, p.client_glue()) {
                    let f = glue.own_perm_fn(&mut m, p)?;
                    m.functions.push(f);
                }
            }
            // Client code's reads of another entity's components, and of its
            // world's, realm's and experience's [D3].
            if any(&m, client::CARRIER) {
                let f = glue.carrier_fn(&mut m)?;
                m.functions.push(f);
            }
            for c in 0..frames.len() {
                for kind in ["sync", "owner", "settings"] {
                    let name = patina_ir::remote_part_name(c as u16, kind);
                    if any(&m, &name) {
                        let f = glue.remote_part_fn(&mut m, c, kind, &frames)?;
                        m.functions.push(f);
                    }
                }
            }
            // Each request client code sends [A7; items-screens-1].
            let sent: std::collections::BTreeSet<String> = m
                .functions
                .iter()
                .flat_map(|f| {
                    let mut out = Vec::new();
                    each_inst(&f.body, &mut |i| {
                        if let patina_ir::Inst::Call {
                            callee: patina_ir::Callee::Func(n),
                            ..
                        } = i
                            && n.starts_with(requests::SEND)
                        {
                            out.push(n.clone());
                        }
                    });
                    out
                })
                .collect();
            for name in sent {
                let rest = &name[requests::SEND.len()..];
                let Some((comp, req)) = rest.split_once('.') else {
                    continue;
                };
                let found = input.components.iter().find_map(|c| {
                    let h = c
                        .handlers
                        .iter()
                        .find(|h| c.name == comp && h.request.as_deref() == Some(req))?;
                    Some((c, h))
                });
                let Some((c, h)) = found else {
                    return Err(format!(
                        "client code sends `{comp}.{req}`, which no handler hears"
                    ));
                };
                let f = glue.send_fn(&mut m, c, h)?;
                m.functions.push(f);
            }
            // A colour, a sound, particles and a shake [items-screens-1].
            if any(&m, client::COLOUR) {
                let f = glue.colour_fn(&mut m);
                m.functions.push(f);
            }
            if any(&m, client::CUE) {
                let f = glue.cue_fn(&mut m)?;
                m.functions.push(f);
            }
            if any(&m, client::PARTICLES) {
                let f = glue.particles_fn(&mut m)?;
                m.functions.push(f);
            }
            // A cue client code kept, stopped [P6; tags-and-cues].
            if any(&m, client::STOP_CUE) {
                let f = glue.stop_cue_fn(&mut m)?;
                m.functions.push(f);
            }
            if any(&m, client::SHAKE) {
                let f = glue.shake_fn(&mut m)?;
                m.functions.push(f);
            }
            if any(&m, client::ME) {
                let f = glue.me_fn(&mut m)?;
                m.functions.push(f);
            }
            // Each component whose `sync(owner)` vars client code reads: whether
            // this machine has its owner's part (the owner's rule, 2026-11-24).
            let mut owners: std::collections::BTreeSet<usize> = Default::default();
            for f in &m.functions {
                each_inst(&f.body, &mut |i| {
                    if let patina_ir::Inst::Call {
                        callee: patina_ir::Callee::Func(n),
                        ..
                    } = i
                        && let Some(c) = n.strip_prefix(patina_ir::OWNERS_PART)
                        && let Ok(c) = c.parse::<usize>()
                    {
                        owners.insert(c);
                    }
                });
            }
            for c in owners {
                glue.owner_reads.borrow_mut().insert(c);
                let st = glue.client_state(&mut m);
                let f = glue.owners_fn(&frames, c, st.faulted)?;
                m.functions.push(f);
            }
            // This machine's own input, as client code reads it [P1, D5; client-team].
            add_input_fns(&mut m, &glue)?;
            // A ray, before the camera's and the pointer's members it reads [tier 1].
            for name in client::RAY_FNS {
                if any(&m, name) {
                    let f = glue.ray_fn(&mut m, name)?;
                    m.functions.push(f);
                }
            }
            // The camera moved [tier 1]: before the camera's members, whose forward
            // `move_to` reads for an angle not given.
            for name in client::CAMERA_CONTROL_FNS {
                if any(&m, name) {
                    let f = glue.camera_control_fn(&mut m, name)?;
                    m.functions.push(f);
                }
            }
            for name in client::CAMERA_FNS {
                if any(&m, name) {
                    let f = glue.camera_fn(&mut m, name)?;
                    m.functions.push(f);
                }
            }
            for name in client::POINTER_FNS {
                if any(&m, name) {
                    let f = glue.pointer_fn(&mut m, name)?;
                    m.functions.push(f);
                }
            }
            for name in client::CROSSHAIR_FNS {
                if any(&m, name) {
                    let f = glue.crosshair_fn(&mut m, name)?;
                    m.functions.push(f);
                }
            }
            // Input contexts and rumble [tier 1].
            for name in client::INPUT_CONTEXT_FNS {
                if any(&m, name) {
                    let f = glue.input_context_fn(&mut m, name)?;
                    m.functions.push(f);
                }
            }
            if any(&m, client::NOTIFY) {
                let f = glue.notify_fn(&mut m)?;
                m.functions.push(f);
            }
            if any(&m, client::RUMBLE) {
                let f = glue.rumble_fn(&mut m)?;
                m.functions.push(f);
            }
            // What the player would use [tier 1].
            if any(&m, client::WOULD_USE) {
                let f = glue.would_use_fn(&mut m)?;
                m.functions.push(f);
            }
            // The player's device [tier 1].
            for name in client::DEVICE_FNS {
                if any(&m, name) {
                    let f = glue.device_fn(&mut m, name)?;
                    m.functions.push(f);
                }
            }
            // A client call the engine refused is reported with its line.
            let refusing = client::REFUSING_FNS.iter().any(|f| m.function(f).is_some());
            if refusing {
                m.functions.push(client::report_refused_fn());
            }
            let st = glue.client_state(&mut m);
            if client::client_faults(&mut m, st, &client_names) || refusing {
                let f = glue.report_fn(&mut m)?;
                m.functions.push(f);
                client::drop_unused_fault(&mut m);
            }
        }
        // Brushes [E1 to E7; rung 16]: each an extender of the editor's `enki:brush`,
        // a `cell` brush per target and an `on stroke` brush over the stroke's area,
        // its code returning at a fault.
        let brushes: Vec<brushes::Brush<'_>> = input
            .components
            .iter()
            .enumerate()
            .filter(|(_, c)| c.is_brush() && c.foreign.is_none())
            .filter_map(|(ci, c)| {
                let kind = match c.fns.iter().find(|f| f.name == "cell") {
                    Some(cell) => {
                        m.function(&cell.qualified)?;
                        brushes::Kind::Cell(cell.qualified.clone())
                    }
                    None => {
                        let h = c.handlers.iter().find(|h| h.event == "stroke")?;
                        m.function(&h.qualified)?;
                        brushes::Kind::Stroke(h.qualified.clone())
                    }
                };
                let seeded = m.functions.iter().any(|f| {
                    f.name.split_once('.').is_some_and(|(n, _)| n == c.name)
                        && (calls(&f.body, patina_ir::BRUSH_RANDOM)
                            || calls(&f.body, brushes::SCATTER))
                });
                // A `cell` brush's own mask [E3; brush-mask]; the checker refuses one
                // beside `on stroke` (P0953).
                let mask = matches!(kind, brushes::Kind::Cell(_))
                    .then(|| c.fns.iter().find(|f| f.name == "mask"))
                    .flatten()
                    .map(|f| f.qualified.clone());
                Some(brushes::Brush {
                    index: ci,
                    sig: c,
                    id: format!("{}:{}", input.mod_id, decls::snake(&c.name)),
                    kind,
                    layout: patina_ir::frame::layout(c),
                    options: c
                        .settings
                        .iter()
                        .map(|s| brushes::option_of(s, input.prelude))
                        .collect(),
                    seeded,
                    mask,
                })
            })
            .collect();
        // The kernel points the mod extends: `enki:brush` for its brushes, and the
        // editor's gizmo point for its gizmos [E5; rung 18], with one `describe` and
        // one `invoke` between them.
        let mut points = Vec::new();
        if !brushes.is_empty() {
            points.push(brushes::export(&mut m, &brushes, input.prelude)?);
        }
        let gizmos = gizmos::of_components(
            &m,
            input.key_ns,
            input.components,
            input.foreign,
            input.prelude,
        )?;
        if !gizmos.is_empty() {
            points.push(gizmos::export(&mut m, &gizmos)?);
        }
        if !points.is_empty() {
            brushes::exports(&glue, &mut m, &points)?;
        }
        // An event that carries values is raised by a function of its own.
        let emitted: Vec<(String, String)> = glue.emits.borrow().iter().cloned().collect();
        for (component, event) in &emitted {
            let found = input
                .components
                .iter()
                .find(|c| c.name == *component)
                .and_then(|c| c.event(event).map(|(_, e)| (c, e)));
            let Some((c, e)) = found else {
                return Err(format!(
                    "a body emits `{component}.{event}`, which is declared nowhere"
                ));
            };
            let f = glue.emit_values_fn(&mut m, c, e);
            m.functions.push(f);
        }
        if emitted.iter().any(|(c, _)| !glue.blocks.contains(c)) {
            let f = glue.emit_with(&mut m)?;
            m.functions.push(f);
        }
        // A trait's event, raised beside the component's own [crossmod-1 E1].
        let trait_emitted: Vec<(String, String)> =
            glue.trait_emits.borrow().iter().cloned().collect();
        for pair in &trait_emitted {
            let raises = glue.trait_raises.get(pair).cloned().unwrap_or_default();
            let f = glue.emit_trait_fn(&mut m, &pair.0, &pair.1, &raises)?;
            m.functions.push(f);
        }
        if calling::calls(&m, glue_ext::EMIT_SUMMED) {
            let f = glue.emit_summed(&mut m)?;
            m.functions.push(f);
        }
        if calling::calls(&m, glue_ext::EMIT_SYNC) {
            let f = glue.emit_sync(&mut m)?;
            m.functions.push(f);
        }
        // A block's events are raised on its cell [E8].
        if calling::calls(&m, blocks::EMIT_BLOCK) {
            let f = glue.emit_block_fn(&mut m)?;
            m.functions.push(f);
        }
        // Asset settings (and lists of them) turned back into keys, one glue per
        // registry used.
        for fr in &frames {
            for s in &fr.component.settings {
                if let Some(name) = self.asset_glue(s.ty.item().unwrap_or(s.ty)) {
                    let registry = name
                        .strip_prefix("patina.host.asset_key.")
                        .unwrap_or_default()
                        .to_string();
                    if m.function(&name).is_none() {
                        let f = glue.asset_key(&mut m, &registry, self.server_asset(s.ty))?;
                        m.functions.push(f);
                    }
                }
            }
        }
        // And for what else the code turns back into a key (a drop's kind, [H6]).
        for registry in calling::called_with_prefix(&m, "patina.host.asset_key.") {
            if m.function(&glue_ext::asset_key_name(&registry)).is_none() {
                let f = glue.asset_key(&mut m, &registry, false)?;
                m.functions.push(f);
            }
        }
        // Saving and restoring frames, for calls that can fail.
        for f in glue.frame_saves(&frames) {
            m.functions.push(f);
        }
        for &(ci, fi) in &remote {
            let f = &input.components[ci].fns[fi];
            let mut params = Vec::new();
            for p in &f.params {
                params.extend(patina_ir::lower::flat(p.ty));
            }
            let results = patina_ir::lower::flat_result(f.ret, f.fails);
            let access = input.access.get(&(ci, BodyRef::Fn(fi)));
            let e = glue.remote_entry(
                &mut m,
                &frames,
                ci,
                f,
                &reach(input.components, ci),
                &params,
                &results,
                access,
            )?;
            m.functions.push(e);
            // Its guard: whether a caller's frames must go to the host around the
            // call. Not when the call is on another entity and the callee's code
            // stays there, or nothing it reaches can touch a component the caller
            // holds (lowering passes the frame table to that guard alone).
            let guard = patina_ir::remote_guard(&f.qualified);
            if calling::calls(&m, &guard) {
                m.functions.push(match access {
                    Some(a) if a.guard_reads_frames() => {
                        let elsewhere: Vec<u16> = a.elsewhere.iter().copied().collect();
                        calling::remote_guard_framed_fn(&guard, &elsewhere)
                    }
                    _ => calling::remote_guard_fn(&guard, access.is_some_and(|a| !a.reaches)),
                });
            }
        }
        // The reader of a waiting call's result, for the mod's own function waited on
        // from another entity: the result comes on the task's key as it does across
        // mods [M3; patina-1.0.md 166].
        for c in input.components.iter().filter(|c| c.foreign.is_none()) {
            for f in &c.fns {
                let name = patina_ir::remote_answer_entry(&f.qualified);
                if m.function(&name).is_none() && calling::calls(&m, &name) {
                    m.functions.push(glue.remote_answer_entry(f));
                }
            }
        }
        // A dependency's function called on another entity goes through the host,
        // by its id, the component's type and its signature [X4; rung 13].
        let mut function_calls: Vec<(u64, String, u64)> = Vec::new();
        // Whether a dependency's code can come back into this mod's components
        // within the call: only through a trait one of them offers (X3; a
        // dependency can't name this mod's components or functions, and what it
        // emits is heard in runs of their own). When none offers one, the run's
        // frames stay where they are across the call: the callee can neither see
        // nor change them [ladder-on-base, the cross-mod fuel].
        let comes_back = input.components.iter().any(|c| !c.offers.is_empty());
        {
            let key = |a: u16| glue.amount_key(&format!("#{a}")).unwrap_or_default();
            for c in input.foreign {
                for f in &c.fns {
                    // One that waits, where the caller waits with it: its entry and
                    // the reader of the result its signal brings [crossmod-1 W].
                    let waits = patina_ir::remote_wait_entry(&f.qualified);
                    let waited = m.function(&waits).is_none() && calling::calls(&m, &waits);
                    if waited {
                        let e = glue.remote_wait_entry(c, f)?;
                        m.functions.push(e);
                        m.functions.push(glue.remote_answer_entry(f));
                        let guard = patina_ir::remote_guard(&f.qualified);
                        if m.function(&guard).is_none() && calling::calls(&m, &guard) {
                            m.functions.push(calling::remote_guard_fn(&guard, false));
                        }
                    }
                    let entry = patina_ir::remote_entry(&f.qualified);
                    if m.function(&entry).is_some() || !calling::calls(&m, &entry) {
                        if waited {
                            function_calls.push((
                                xcalls::function_id(&f.qualified),
                                f.qualified.clone(),
                                xcalls::signature(input.prelude, f, &key),
                            ));
                        }
                        continue;
                    }
                    let e = glue.foreign_entry(c, f)?;
                    m.functions.push(e);
                    // When it may come back into this mod, the run's frames go to
                    // the host around it.
                    let guard = patina_ir::remote_guard(&f.qualified);
                    if calling::calls(&m, &guard) {
                        m.functions.push(if comes_back {
                            calling::remote_guard_fn(&guard, false)
                        } else {
                            calling::remote_guard_never_fn(&guard)
                        });
                    }
                    function_calls.push((
                        xcalls::function_id(&f.qualified),
                        f.qualified.clone(),
                        xcalls::signature(input.prelude, f, &key),
                    ));
                }
            }
        }
        if calling::calls(&m, xcalls::XCALL) {
            let f = glue.xcall_fn(&mut m)?;
            m.functions.push(f);
        }
        // One that can fail: its failure is an answer [crossmod-1].
        if calling::calls(&m, xcalls::XCALL_FAILING) {
            let f = glue.xcall_failing_fn(&mut m)?;
            m.functions.push(f);
        }
        // `if mod`: whether a dependency loaded, on an engine that says [crossmod-1 O,
        // the engine's E2].
        if calling::calls(&m, patina_ir::MOD_LOADED) {
            if self.bundle.description.features.get("mod_loaded") != Some(&true) {
                return Err(
                    "this engine can't say whether a mod is loaded (`mod_loaded`, crossmod-1 E2): `if mod` isn't built against it"
                        .into(),
                );
            }
            let f = glue.mod_loaded_fn(&mut m)?;
            m.functions.push(f);
        }
        // A dependency's `extend` function: a free function's call [K2c; base-lib-4].
        if calling::calls(&m, xcalls::XFREE) {
            let f = glue.xfree_fn(&mut m)?;
            m.functions.push(f);
        }
        // One that waits [crossmod-1 W].
        if calling::calls(&m, xcalls::CALL_WAITING) {
            let f = glue.call_waiting_fn(&mut m)?;
            m.functions.push(f);
        }
        if glue.logs_refusals {
            for f in glue.log_refusals(&mut m)? {
                glue::add_once(&mut m, f);
            }
        }
        // The trait functions called on things other mods may offer, by id: what
        // every system of the mod declares it may call.
        let mut method_calls: Vec<u64> = thunks.iter().filter_map(|t| t.id).collect();
        // The trait functions the mod's items call on their own stacks, through
        // `calls.call-on-item` [items-1, R12.5].
        for name in calling::called_with_prefix(&m, "patina.item_trait.") {
            // The trait's name may hold a `.` (`two.Glow`, held by its mod's name),
            // its function's never [X1].
            let found = name.rsplit_once('.').and_then(|(tname, fname)| {
                let t = usize::from(input.prelude.trait_named(tname)?);
                let method = input.prelude.traits[t]
                    .fns
                    .iter()
                    .position(|f| f.name == fname)?;
                Some((t as u16, method, tname, fname))
            });
            let Some((t, method, tname, fname)) = found else {
                return Err(format!(
                    "a body calls `{name}`, which is no trait's function"
                ));
            };
            // A trait only this mod can name is offered by no other mod's item.
            let method_id = offers::crosses(input.prelude, t)
                .then(|| offers::method_id(offers::owner(input.prelude, t), tname, fname));
            method_calls.extend(method_id);
            let f = glue.item_trait_thunk(&mut m, input.prelude, t, method, method_id)?;
            m.functions.push(f);
        }
        // The trait functions the mod's code calls on a dependent's struct its data
        // holds, through `calls.call-struct` [K5; E19]: declared with the others, so
        // the host stages what the struct's offer reads and writes. Undeclared, a
        // dependent's acting function (a game's `QuestReward.give`) ran with none of
        // its writes staged, and changed nothing. Kept apart until the declarations:
        // they need no trait host call.
        let mut struct_calls: Vec<u64> = Vec::new();
        for tm in calling::called_with_prefix(&m, patina_ir::DATA_CALL_STRUCT) {
            let found = tm.split_once('.').and_then(|(t, k)| {
                let t = t.parse::<u16>().ok()?;
                let tr = input.prelude.traits.get(t as usize)?;
                let tf = tr.fns.get(k.parse::<usize>().ok()?)?;
                Some((t, &tr.name, &tf.name))
            });
            let Some((t, tname, fname)) = found else {
                return Err(format!(
                    "a body calls `{}{tm}`, which is no trait's function",
                    patina_ir::DATA_CALL_STRUCT
                ));
            };
            struct_calls.push(offers::method_id(
                offers::owner(input.prelude, t),
                tname,
                fname,
            ));
        }
        // A `Script` a dependent's data names, called through `calls.call-script`
        // [Q1]: declared as the struct calls are, so the host stages what the
        // script's offer reads.
        if !calling::called_with_prefix(&m, patina_ir::DATA_CALL_SCRIPT).is_empty() {
            struct_calls.push(offers::script_shape());
        }
        method_calls.sort_unstable();
        method_calls.dedup();
        // A trait other mods can name that the mod offers nowhere itself is
        // searched for in a region by `offering-near`, which finds block cells too
        // [E7]: what it finds is called by its handle. A mod that offers the trait
        // keeps the entity search, whose things it can tell its own by.
        // In a mod whose things are wide, every such search: its things say whose
        // offer they are, so the mod's own are called directly.
        let near = |t: usize| {
            offers::crosses(input.prelude, t as u16)
                && (wide
                    || !input.components.iter().any(|c| {
                        (c.is_component() || c.is_block())
                            && c.offers.iter().any(|(o, _)| *o as usize == t)
                    }))
        };
        let trait_queries = calling::called_with_prefix(&m, "patina.query.trait.");
        // Whether the mod's code searches for a trait in a region, and whether
        // everywhere: a search's first argument says whether it names a region.
        let searched = |name: &str| {
            let entry = patina_ir::query_trait_entry(name);
            let (mut region, mut everywhere) = (false, false);
            for f in &m.functions {
                each_inst(&f.body, &mut |i| {
                    if let patina_ir::Inst::Call {
                        callee: patina_ir::Callee::Func(n),
                        args,
                        ..
                    } = i
                        && *n == entry
                    {
                        let named = args.first() == Some(&patina_ir::Operand::I32(1));
                        region |= named;
                        everywhere |= !named;
                    }
                });
            }
            (region, everywhere)
        };
        let search_of = |name: &str| -> calling::Near {
            let t = input.prelude.trait_named(name).map(usize::from);
            match (t.is_some_and(near), searched(name)) {
                (true, (true, false)) => calling::Near::Region,
                (true, (true, true)) => calling::Near::RegionAndEverywhere,
                _ => calling::Near::No,
            }
        };
        let searches: Vec<(String, calling::Near)> = trait_queries
            .iter()
            .map(|name| (name.clone(), search_of(name)))
            .collect();
        let finds_near = searches.iter().any(|(_, s)| *s != calling::Near::No);
        let mut declared_methods = method_calls.clone();
        declared_methods.extend(struct_calls);
        declared_methods.sort_unstable();
        declared_methods.dedup();
        if !method_calls.is_empty() {
            // A wide thing is called by its lasting form, never by a found handle.
            let f = glue.trait_host_call_fn(&mut m, finds_near && !wide, false)?;
            m.functions.push(f);
            // A trait's function that can fail answers its failure marked, through
            // a host call of its own: only a mod that calls one has it [crossmod-1].
            if thunks.iter().any(|th| {
                input.prelude.traits[th.t as usize].fns[th.method]
                    .fails
                    .is_some()
            }) {
                let f = glue.trait_host_call_fn(&mut m, finds_near && !wide, true)?;
                m.functions.push(f);
            }
        }
        // `entity.Trait?`: one entity asked for its thing of the trait [crossmod-1 T,
        // the engine's E6].
        let mut asked_traits: Vec<u16> = Vec::new();
        for t in 0..input.prelude.traits.len() as u16 {
            let name = patina_ir::thing_on_entry(t);
            if m.function(&name).is_none() && calling::calls(&m, &name) {
                if self.bundle.description.features.get("offering_on") != Some(&true) {
                    return Err(format!(
                        "this engine can't ask one entity for a trait's thing (`offering_on`, crossmod-1 E6): `entity.{}?` isn't built against it",
                        input.prelude.traits[t as usize].name
                    ));
                }
                let f = glue.thing_on_fn(&mut m, input.prelude, t, wide)?;
                m.functions.push(f);
                asked_traits.push(t);
            }
        }
        for th in &thunks {
            let f = if wide {
                glue.wide_trait_thunk(
                    &mut m,
                    input.prelude,
                    th.t,
                    th.method,
                    &th.own,
                    &th.own_blocks,
                    th.id,
                )?
            } else {
                glue.trait_thunk(&mut m, input.prelude, th.t, th.method, &th.own, th.id)
            };
            m.functions.push(f);
            // Its guard: a thing of the mod's own whose function stays on its
            // entity needs nothing of the caller's frames, unless it is the
            // caller's entity; anything else may come back.
            let tr = &input.prelude.traits[th.t as usize];
            let name = format!("{}.{}", tr.name, tr.fns[th.method].name);
            let stays: Vec<u64> = th
                .own
                .iter()
                .filter(|(_, entry)| {
                    input.components.iter().enumerate().any(|(ci, c)| {
                        c.fns.iter().enumerate().any(|(fi, f)| {
                            patina_ir::remote_entry(&f.qualified) == *entry
                                && input
                                    .access
                                    .get(&(ci, BodyRef::Fn(fi)))
                                    .is_some_and(|a| !a.reaches)
                        })
                    })
                })
                .map(|(id, _)| *id)
                .collect();
            m.functions.push(calling::trait_guard_fn(
                &patina_ir::trait_guard(&name),
                &stays,
            ));
        }
        // A wide thing's calls find an entity again by its id, and reach another
        // mod's block by its cell.
        if calling::calls(&m, calling::RESOLVE) {
            let f = glue.resolve_fn(&mut m)?;
            m.functions.push(f);
        }
        if calling::calls(&m, calling::CALL_ON_CELL) {
            let f = glue.call_on_cell_fn(&mut m)?;
            m.functions.push(f);
        }
        // Queries [T1]: by a trait other mods can name (the host finds what the
        // mods' declarations say offers it, in the shape this mod was built
        // against), by a trait only this mod can name (its own offering
        // components), or by a component. One host function finds each.
        let component_queries = calling::called_with_prefix(&m, "patina.query.component.");
        // The entity search, unless every search is for a trait in a region that
        // `offering-near` answers.
        if !component_queries.is_empty()
            || searches.iter().any(|(_, s)| *s != calling::Near::Region)
        {
            let find = glue.query_find_fn(&mut m)?;
            m.functions.push(find);
        }
        if finds_near {
            let f = glue.query_near_fn(&mut m)?;
            m.functions.push(f);
        }
        // The traits other mods can name that this mod asks for or calls through.
        let mut traits_used: Vec<u16> = thunks
            .iter()
            .filter(|th| th.id.is_some())
            .map(|th| th.t)
            .collect();
        for name in &trait_queries {
            let Some(t) = input.prelude.trait_named(name).map(usize::from) else {
                return Err(format!("a body asks for `{name}`, which is no trait"));
            };
            let f = if offers::crosses(input.prelude, t as u16) {
                traits_used.push(t as u16);
                Glue::query_trait_fn(
                    name,
                    offers::trait_id(input.prelude, t as u16),
                    offers::shape_id(input.prelude, t as u16),
                    searches
                        .iter()
                        .find(|(n, _)| n == name)
                        .map_or(calling::Near::No, |(_, s)| *s),
                )
            } else {
                let own: Vec<u64> = input
                    .components
                    .iter()
                    .filter(|c| c.is_component() && c.offers.iter().any(|(o, _)| *o as usize == t))
                    .map(part_id)
                    .collect();
                if own.len() > 64 {
                    return Err(format!(
                        "`{name}` is offered by {} of the mod's components, and the engine searches for at most 64 kinds at once",
                        own.len()
                    ));
                }
                Glue::query_own_trait_fn(&mut m, name, &own)
            };
            m.functions.push(f);
        }
        for name in &component_queries {
            // The mod's own, or a dependency's, keyed in its namespace
            // (`base:health`) [ladder-on-base C3].
            let Some(c) = input
                .components
                .iter()
                .chain(input.foreign)
                .find(|c| c.is_component() && c.name == *name)
            else {
                return Err(format!("a body asks for `{name}`, which is no component"));
            };
            let id = match &c.foreign {
                Some(module) => type_id(&format!(
                    "{}:{}",
                    input.prelude.key_ns(module),
                    decls::snake(&c.name)
                )),
                None => part_id(c),
            };
            let f = Glue::query_component_fn(&mut m, name, id);
            m.functions.push(f);
        }
        // A trait asked of one entity, or whose event a handler hears: used, so the
        // host searches for it and hands its events from a mod this one doesn't
        // depend on [crossmod-1 E1, E6].
        traits_used.extend(asked_traits);
        for c in input.components {
            for h in &c.handlers {
                if let Some((owner, _)) = &h.script
                    && let Some(name) = patina_sema::items::owner_trait(owner)
                    && let Some(t) = input.prelude.trait_named(name).map(usize::from)
                {
                    traits_used.push(t as u16);
                }
            }
        }
        traits_used.sort_unstable();
        traits_used.dedup();

        let mut systems = Vec::new();
        let mut handlers = Vec::new();
        let mut system_fns = Vec::new();
        // Every part of the mod: a run reaches its own entity's and, through calls,
        // other entities'.
        let mut all_parts: Vec<u64> = Vec::new();
        let mut all_writes: Vec<u64> = Vec::new();
        for fr in &frames {
            for part in &fr.parts {
                let id = type_id(&part.key(input.key_ns));
                if !all_parts.contains(&id) {
                    all_parts.push(id);
                }
                if !part.settings && !all_writes.contains(&id) {
                    all_writes.push(id);
                }
            }
        }
        // A dependency's component a component of the mod needs: its base part, read
        // to know the run may go [K2a].
        for fr in &frames {
            for n in &fr.component.needs {
                if let Some(&id) = glue.foreign_types.get(&n.component)
                    && !all_parts.contains(&id)
                {
                    all_parts.push(id);
                }
            }
        }
        // What the mod's code asks of a dependency's components on an entity
        // (`with CoinPurse`): read through the bundle by the component's type
        // [X4; rung 13].
        for c in input.foreign {
            let name = patina_ir::lower::has_component(&c.name);
            if m.functions.iter().any(|f| calls(&f.body, &name)) {
                let module = c.foreign.as_deref().unwrap_or_default();
                let id = xcalls::component_type(input.prelude.key_ns(module), &c.name);
                if !all_parts.contains(&id) {
                    all_parts.push(id);
                }
            }
        }
        // A creature's hooks: what its brain files name, and what another mod's
        // may [H2, X4].
        let hooks = hooks::hooks(input.prelude, input.components, &|c| c.public);
        // Paused calls: the functions that wait, their sites, and `start` [M2, M3].
        let state = m.global(0);
        let mut resumables = Vec::new();
        let mut reaches = Vec::new();
        let mut wait_sites = Vec::new();
        // Every wait of the mod's functions, for a brain task's frames to be at,
        // and the same waits as a task hook declares them to the engine (D13).
        let mut hook_sites: Vec<(u32, u32, u64)> = Vec::new();
        let mut hook_waits: Vec<patina_ir::lower::WaitSite> = Vec::new();
        for (ci, body, lowered) in &input.bodies {
            let BodyRef::Fn(fi) = body else { continue };
            let f = &input.components[*ci].fns[*fi];
            if !f.waits {
                continue;
            }
            hook_sites.extend(
                lowered
                    .sites_wait
                    .iter()
                    .map(|w| (w.function, w.site, w.layout)),
            );
            hook_waits.extend(lowered.sites_wait.iter().cloned());
            // A brain task's frames are the engine's to keep in its task's slot
            // (E2): it is never a task of the task system unless code `start`s it.
            let fid = patina_ir::suspend::function_id(&f.qualified);
            let brain_task = hooks.iter().any(|h| {
                h.shape == patina_sema::brains::SlotShape::Task && h.qualified == f.qualified
            });
            if brain_task && !starts(&m, fid) {
                continue;
            }
            resumables.push(tasks::Resumable {
                fid: patina_ir::suspend::function_id(&f.qualified),
                qualified: f.qualified.clone(),
                component: *ci,
                params: tasks::resumable_params(f),
                results: patina_ir::lower::flat_result(f.ret, f.fails),
                label: labels.get(&(*ci, *body)).copied().unwrap_or(0),
            });
            reaches.push(reach(input.components, *ci));
            wait_sites.extend(lowered.sites_wait.iter().cloned());
        }
        // A started call keeps the player whose run started it at its stack's
        // bottom, a frame the engine keeps as any other [B6].
        // Once a release declares it, every later one does [Q36].
        let player_frame = glue.acts && (!resumables.is_empty() || input.player_frame_kept);
        if player_frame {
            wait_sites.push(tasks::player_frame_site_decl());
        }
        // `on load`: a component whose paused call was lost hears it [M4].
        let mut loads: Vec<tasks::WorldDispatch<'_>> = Vec::new();
        for (ci, c) in input.components.iter().enumerate() {
            for (hi, h) in c.handlers.iter().enumerate() {
                if h.script.is_none() && Some(h.event_id) == self.resolved.load_event {
                    loads.push(tasks::WorldDispatch {
                        component: ci,
                        variant: tasks::LOAD,
                        handler: h,
                        label: labels
                            .get(&(ci, BodyRef::Handler(hi)))
                            .copied()
                            .unwrap_or(0),
                        reach: reach(input.components, ci),
                    });
                }
            }
        }
        let task_runs = !resumables.is_empty() || !loads.is_empty();
        let spawns = m
            .functions
            .iter()
            .any(|f| calls(&f.body, patina_ir::lower::SPAWN));
        // A brain task that waits needs the task runtime, not the task system.
        let brain_tasks_wait = hooks
            .iter()
            .any(|h| h.shape == patina_sema::brains::SlotShape::Task && h.resumable);
        if task_runs || spawns || brain_tasks_wait {
            for f in glue.task_runtime(&mut m, state)? {
                glue::add_once(&mut m, f);
            }
            // A race of several calls counts, keeps and rewinds its calls' frames
            // [O4]: only in a mod that has one.
            let races = [
                patina_ir::lower::task_rt::PUSHED,
                patina_ir::lower::task_rt::KEEP_NEXT,
                patina_ir::lower::task_rt::REWIND,
            ];
            if m.functions
                .iter()
                .any(|f| races.iter().any(|r| calls(&f.body, r)))
            {
                for f in glue.race_runtime(state) {
                    glue::add_once(&mut m, f);
                }
            }
            // The end of a task that answers another mod's waiting call, and the
            // host's end of it [crossmod-1 W].
            for c in input.components {
                for f in c
                    .fns
                    .iter()
                    .filter(|f| patina_sema::waiting::answers_from_task(c, f))
                {
                    let name = patina_sema::waiting::finish_entry(&f.qualified);
                    if m.function(&name).is_none() && calling::calls(&m, &name) {
                        m.functions.push(glue.finish_entry(f));
                    }
                }
            }
            if calling::calls(&m, xcalls::FINISH_WAITING)
                && m.function(xcalls::FINISH_WAITING).is_none()
            {
                let f = glue.finish_waiting_fn(&mut m, state)?;
                m.functions.push(f);
            }
            // Calls of a dependency's function that waits: the signals their
            // results come on [crossmod-1 W].
            if glue.call_waits {
                for f in glue.signal_runtime(state) {
                    glue::add_once(&mut m, f);
                }
            }
            // Waits for events [I4c]: their runtime and each event's decoder.
            if glue.events {
                for f in glue.event_runtime(&mut m, state) {
                    glue::add_once(&mut m, f);
                }
                for f in glue.event_decoders(&m, input.components)? {
                    glue::add_once(&mut m, f);
                }
            }
        }
        if spawns {
            // A block's code that starts a task starts it on its cell [E6].
            let block_starts = m.functions.iter().any(|f| {
                glue.blocks
                    .iter()
                    .any(|n| f.name.starts_with(&format!("{n}.")))
                    && calls(&f.body, patina_ir::lower::SPAWN)
            });
            let f = glue.spawn(&mut m, input.components, block_starts)?;
            m.functions.push(f);
            if block_starts {
                let f = glue.block_spawn_fn(&mut m)?;
                m.functions.push(f);
            }
        }
        // A paused call that kept a player finds them again when it goes on.
        if m.functions
            .iter()
            .any(|f| calls(&f.body, patina_ir::lower::task_rt::PLAYER_AGAIN))
        {
            let f = glue.player_again_fn(&mut m)?;
            m.functions.push(f);
        }
        // A paused call that kept an entity finds it again when it goes on.
        if m.functions
            .iter()
            .any(|f| calls(&f.body, patina_ir::lower::task_rt::AGAIN))
        {
            let f = glue.again_fn(&mut m)?;
            m.functions.push(f);
        }
        if task_runs {
            for d in &loads {
                let f = glue.world_dispatch(&mut m, d, &frames)?;
                m.functions.push(f);
            }
            // An item's tasks: its parts' starting bytes, for a resume whose item
            // stopped being active [items-1, I-E5].
            let mut item_defaults = std::collections::BTreeMap::new();
            for r in &resumables {
                let c = &input.components[r.component];
                if c.is_item() && !item_defaults.contains_key(&r.component) {
                    if !self.resolved.item_tasks {
                        return Err(format!(
                            "this engine keeps no task an item starts (`{}`): its contract lacks `features.item_tasks`",
                            c.name
                        ));
                    }
                    item_defaults.insert(
                        r.component,
                        item_kinds::item_defaults(
                            c,
                            input.prelude,
                            &self.resolved.asset_registries,
                            self.text_form(input.key_ns).as_ref(),
                        )?,
                    );
                }
            }
            let sys = glue.task_system(
                &mut m,
                state,
                &resumables,
                &frames,
                &reaches,
                &loads,
                &item_defaults,
            )?;
            system_fns.push(sys.name.clone());
            // A resumed call finds the player its run's edits act as again [B6].
            if calls(&sys.body, patina_ir::lower::task_rt::PLAYER_AGAIN)
                && m.function(patina_ir::lower::task_rt::PLAYER_AGAIN)
                    .is_none()
            {
                let f = glue.player_again_fn(&mut m)?;
                m.functions.push(f);
            }
            m.functions.push(sys);
            systems.push(SystemDecl {
                name: tasks::SYSTEM_TASKS.into(),
                read_set: vec![],
                write_set: vec![],
                components: all_parts.clone(),
                writes: all_writes.clone(),
            });
        }
        // World events (a player joined or left), to the components on the world's
        // carrier that handle them [M1].
        let mut world: Vec<tasks::WorldDispatch<'_>> = Vec::new();
        let mut world_bits = 0u64;
        for (ci, c) in input.components.iter().enumerate() {
            for (hi, h) in c.handlers.iter().enumerate() {
                if h.script.is_some() {
                    continue;
                }
                let Some(&(variant, bit)) = self.resolved.world_events.get(&h.event_id) else {
                    continue;
                };
                world_bits |= 1 << bit;
                world.push(tasks::WorldDispatch {
                    component: ci,
                    variant,
                    handler: h,
                    label: labels
                        .get(&(ci, BodyRef::Handler(hi)))
                        .copied()
                        .unwrap_or(0),
                    reach: reach(input.components, ci),
                });
            }
        }
        if !world.is_empty() {
            let fs = glue.world_system(&mut m, &world, &frames)?;
            for f in fs {
                if f.name == "patina.sys.world" {
                    system_fns.push(f.name.clone());
                }
                glue::add_once(&mut m, f);
            }
            // A team's event finds its player again by their lasting id.
            if m.function(patina_ir::lower::task_rt::PLAYER_AGAIN)
                .is_none()
                && m.functions
                    .iter()
                    .any(|f| calls(&f.body, patina_ir::lower::task_rt::PLAYER_AGAIN))
            {
                let f = glue.player_again_fn(&mut m)?;
                m.functions.push(f);
            }
            systems.push(SystemDecl {
                name: tasks::SYSTEM_WORLD.into(),
                read_set: vec![],
                write_set: vec![],
                components: all_parts.clone(),
                writes: all_writes.clone(),
            });
            // It hears world events only, which no scope narrows.
            handlers.push(HandlerDecl {
                system: tasks::SYSTEM_WORLD.into(),
                entity_kinds: 0,
                host_kinds: world_bits,
                scope: None,
            });
        }
        // A block type's handlers [B1, B4, B5]: one system hears the mod's block
        // events (a use, 27), its timers' runs (28) and its catch-ups (29), each
        // type's by its key.
        let mut block_runs: Vec<blocks::BlockRuns<'_>> = Vec::new();
        let mut block_timer_decls: Vec<decls::BlockTimerDecl> = Vec::new();
        let mut block_catch_ups: Vec<String> = Vec::new();
        let mut block_events: Vec<(String, u8)> = Vec::new();
        for (ci, c) in input.components.iter().enumerate() {
            if !c.is_block() || c.handlers.is_empty() {
                continue;
            }
            let key = c
                .block
                .as_ref()
                .and_then(|b| b.def.as_ref())
                .map(|d| d.key.clone())
                .ok_or_else(|| format!("the block `{}` has no definition", c.name))?;
            // The components it needs, kept on its cells [B3; blocks-1b].
            let mut held = Vec::new();
            for n in &c.needs {
                let Some(ni) = input
                    .components
                    .iter()
                    .position(|x| x.name == n.component && x.is_component() && x.foreign.is_none())
                else {
                    continue;
                };
                let hc = &input.components[ni];
                // Coins and maps of items or coins are kept in the engine's cells on
                // the block, which an engine without them has none of [B3].
                let cells = decls::holds_cells(hc);
                if cells && self.bundle.description.features.get("block_cells") != Some(&true) {
                    return Err(format!(
                        "`{}` keeps items or coins on `{}`'s cells, and this engine keeps none on a block (it has no `block_cells`)",
                        hc.name, c.name
                    ));
                }
                let Some(part) = decls::held_part(hc) else {
                    // Only coins: no record, its frame starts empty.
                    if cells {
                        held.push(blocks::HeldNeed {
                            index: ni as u16,
                            name: hc.name.clone(),
                            decode: String::new(),
                            encode: String::new(),
                            key: String::new(),
                            default: Vec::new(),
                            record: false,
                        });
                    }
                    continue;
                };
                let (decode, encode) = match decls::held_part_is_own(hc, &part) {
                    true => (
                        glue::decode_name(input.key_ns, &part),
                        glue::encode_name(input.key_ns, &part),
                    ),
                    false => blocks::held_codec_names(input.key_ns, &part),
                };
                held.push(blocks::HeldNeed {
                    index: ni as u16,
                    name: hc.name.clone(),
                    decode,
                    encode,
                    key: decls::held_key(input.key_ns, &part),
                    default: decls::default_bytes(
                        hc,
                        &part,
                        input.prelude,
                        &self.resolved.asset_registries,
                        self.text_form(input.mod_id).as_ref(),
                        decls::component_words(&self.bundle),
                    )?,
                    record: true,
                });
            }
            let mut r = blocks::BlockRuns {
                held,
                component: ci,
                key: key.clone(),
                on_use: None,
                timers: Vec::new(),
                catch_up: None,
                events: Vec::new(),
                placed: None,
                broken: None,
                neighbour: None,
                screen_closed: None,
            };
            // The kinds of block event the type is heard for (`BlockEventDecl`):
            // 1 placed, 2 broken, 4 neighbour changed, 8 used, 16 a screen about
            // the cell closed.
            let mut kinds = 0u8;
            for (hi, h) in c.handlers.iter().enumerate() {
                let label = labels
                    .get(&(ci, BodyRef::Handler(hi)))
                    .copied()
                    .unwrap_or(0);
                if h.every.is_some() {
                    // Its code is the timer's function.
                    let Some((fi, f)) = c.fns.iter().enumerate().find(|(_, f)| f.timer == Some(hi))
                    else {
                        continue;
                    };
                    let mut form = h
                        .block_timer
                        .ok_or_else(|| format!("`{}` has no form the engine runs", h.qualified))?;
                    // An engine that can't follow a setting is told its value now; one
                    // that counts only seconds takes no ticks [blocks-1 E4, E5].
                    let features = &self.bundle.description.features;
                    let has = |f: &str| features.get(f) == Some(&true);
                    if !has("block_timer_settings") {
                        form = form.fixed();
                    }
                    let ticks = form.intervals().iter().filter(|i| i.in_ticks()).count();
                    if ticks > 0 && !has("block_timer_ticks") {
                        return Err(format!(
                            "this engine counts a block's timers in seconds (`block_timer_ticks`, blocks-1 E4): `{}` is counted in ticks",
                            h.qualified
                        ));
                    }
                    if ticks > 0 && ticks < form.intervals().len() && !has("block_timer_settings") {
                        return Err(format!(
                            "this engine takes a block timer's range in one count (`block_timer_settings`, blocks-1 E5): `{}` runs from seconds to ticks",
                            h.qualified
                        ));
                    }
                    let label = labels.get(&(ci, BodyRef::Fn(fi))).copied().unwrap_or(0);
                    // The world check its code opens with, when the compiler made one.
                    let check = input
                        .bodies
                        .iter()
                        .any(|(c, which, _)| *c == ci && *which == BodyRef::Check(hi))
                        .then(|| patina_sema::blocks::world_check_name(&h.qualified));
                    // Held in a world where the check is false, on an engine with
                    // block-timer guards; a range timer keeps a due per block and is
                    // asked for each record instead.
                    let guard = (check.is_some()
                        && self.resolved.block_timer_held.is_some()
                        && !matches!(form, patina_sema::items::BlockTimer::Range(..)))
                    .then(|| h.qualified.clone());
                    r.timers.push(blocks::BlockTimer {
                        key: format!("{}:{}", input.mod_id, h.qualified),
                        function: f.qualified.clone(),
                        label,
                        check,
                        guard,
                    });
                    block_timer_decls.push(decls::BlockTimerDecl {
                        name: h.qualified.clone(),
                        block_type: key.clone(),
                        form,
                        settings: c.settings.iter().map(|s| s.name.clone()).collect(),
                    });
                } else if h.event == "use" {
                    r.on_use = Some((h, label));
                    kinds |= 8;
                } else if h.event == "placed" {
                    r.placed = Some((h, label));
                    kinds |= 1;
                } else if h.event == "broken" {
                    r.broken = Some((h, label));
                    kinds |= 2;
                } else if h.event == "neighbour_changed" {
                    r.neighbour = Some((h, label));
                    kinds |= 4;
                } else if h.event == "screen_closed" {
                    // Its screen's close, addressed to its cell [C5; screens-text-1 E3].
                    if self.bundle.description.features.get("block_screen_closed") != Some(&true) {
                        return Err(format!(
                            "this engine doesn't tell a block its screen closed (`block_screen_closed`, screens-text-1 E3): `{}` isn't built against it",
                            h.qualified
                        ));
                    }
                    r.screen_closed = Some((h, label));
                    kinds |= 16;
                } else if h.event == "catch_up" {
                    r.catch_up = Some((h, label));
                    block_catch_ups.push(key.clone());
                } else if let Some((comp, ev)) = &h.script {
                    // An event of its own, raised on its cells [E8]. Another
                    // holder's is never raised on a cell of this type.
                    if *comp != c.name {
                        return Err(format!(
                            "`{}` hears `{comp}.{ev}`: a block hears only the events it raises on its own cells",
                            h.qualified
                        ));
                    }
                    r.events.push((
                        h,
                        label,
                        format!("{}:{}.{ev}", input.key_ns, decls::snake(comp)),
                    ));
                }
            }
            if kinds != 0 {
                block_events.push((key.clone(), kinds));
            }
            block_runs.push(r);
        }
        if !block_runs.is_empty() {
            for f in glue.block_system(&mut m, &block_runs, &frames)? {
                if f.name == blocks::SYSTEM_BLOCKS_FN {
                    system_fns.push(f.name.clone());
                }
                glue::add_once(&mut m, f);
            }
            // A block's screen's close finds its player again by their lasting id
            // [C5; screens-text-1 E3].
            if m.function(patina_ir::lower::task_rt::PLAYER_AGAIN)
                .is_none()
                && m.functions
                    .iter()
                    .any(|f| calls(&f.body, patina_ir::lower::task_rt::PLAYER_AGAIN))
            {
                let f = glue.player_again_fn(&mut m)?;
                m.functions.push(f);
            }
            systems.push(SystemDecl {
                name: blocks::SYSTEM_BLOCKS.into(),
                read_set: vec![],
                write_set: vec![],
                components: all_parts.clone(),
                writes: all_writes.clone(),
            });
            // What its blocks hear, by the host's bits [B3, B4, B5].
            let bb = self
                .resolved
                .block_bits
                .ok_or("this engine delivers no block events to handlers")?;
            let mut bits = 0u64;
            if block_runs
                .iter()
                .any(|r| r.on_use.is_some() || r.hears_changes())
            {
                bits |= 1 << bb.event;
            }
            if block_runs.iter().any(|r| !r.timers.is_empty()) {
                bits |= 1 << bb.timer_runs;
            }
            if block_runs.iter().any(|r| r.catch_up.is_some()) {
                bits |= 1 << bb.catch_ups;
            }
            if block_runs.iter().any(|r| !r.events.is_empty()) {
                bits |= 1 << bb.script_event;
            }
            if let Some((held, _)) = self.resolved.block_timer_held
                && block_runs
                    .iter()
                    .any(|r| r.timers.iter().any(|t| t.guard.is_some()))
            {
                bits |= 1 << held;
            }
            handlers.push(HandlerDecl {
                system: blocks::SYSTEM_BLOCKS.into(),
                entity_kinds: 0,
                host_kinds: bits,
                scope: None,
            });
        }
        // Clients' requests [A7]: one function each, run from the entity system.
        let mut requests: Vec<requests::RequestDispatch<'_>> = Vec::new();
        for (ci, c) in input.components.iter().enumerate() {
            for (hi, h) in c.handlers.iter().enumerate() {
                if h.request.is_none() {
                    continue;
                }
                let Some(label) = labels.get(&(ci, BodyRef::Handler(hi))) else {
                    continue;
                };
                let cases = h
                    .params
                    .iter()
                    .skip(1)
                    .map(|p| match p.ty {
                        Ty::Enum(e) => input.prelude.enums[e as usize].cases.len() as u32,
                        Ty::Opt(t) => match *t {
                            Ty::Enum(e) => input.prelude.enums[e as usize].cases.len() as u32,
                            _ => 0,
                        },
                        _ => 0,
                    })
                    .collect();
                requests.push(requests::RequestDispatch {
                    component: ci,
                    handler: h,
                    label: *label,
                    reach: reach(input.components, ci),
                    cases,
                });
            }
        }
        if !requests.is_empty() {
            let text = requests::text(&requests);
            for r in &requests {
                let f = glue.request_fn(&mut m, r, &frames, text)?;
                m.functions.push(f);
            }
            m.functions.push(requests::values_fn(
                requests::full(&requests),
                text,
                requests::places(&requests),
            ));
            // A record a request carries is found in its kind's entries [rung 13].
            data_fns(&mut m, &glue, input.prelude)?;
            if m.function(patina_ir::lower::task_rt::PLAYER_AGAIN)
                .is_none()
            {
                let f = glue.player_again_fn(&mut m)?;
                m.functions.push(f);
            }
            if m.function(patina_ir::lower::task_rt::AGAIN).is_none() {
                let f = glue.again_fn(&mut m)?;
                m.functions.push(f);
            }
        }
        // Screens' closes [C5; items-screens-1]: one function each, run from the
        // entity system.
        let mut closes: Vec<screens::CloseDispatch<'_>> = Vec::new();
        if let Some((event, _)) = self.resolved.screen_closed {
            for (ci, c) in input.components.iter().enumerate() {
                for (hi, h) in c.handlers.iter().enumerate() {
                    if h.event_id != event || h.script.is_some() {
                        continue;
                    }
                    let Some(label) = labels.get(&(ci, BodyRef::Handler(hi))) else {
                        continue;
                    };
                    closes.push(screens::CloseDispatch {
                        component: ci,
                        handler: h,
                        label: *label,
                        reach: reach(input.components, ci),
                    });
                }
            }
        }
        // A realm's screen closing is heard on the realm's carrier, which the engine
        // names as its subject (`realm_screen_closed`; the owner's decision,
        // 2026-12-05). An engine that names none tells the player's body instead,
        // where the realm's components never hear it.
        if !closes.is_empty()
            && input
                .prelude
                .screens
                .iter()
                .any(|(_, about)| about == "realm")
            && self.bundle.description.features.get("realm_screen_closed") != Some(&true)
        {
            return Err(format!(
                "this engine doesn't tell a realm's components its screen closed (`realm_screen_closed`): `{}` isn't built against it",
                closes[0].handler.qualified
            ));
        }
        if !closes.is_empty() {
            for d in &closes {
                let f = glue.close_fn(&mut m, d, &frames)?;
                m.functions.push(f);
            }
            if m.function(patina_ir::lower::task_rt::PLAYER_AGAIN)
                .is_none()
            {
                let f = glue.player_again_fn(&mut m)?;
                m.functions.push(f);
            }
            if m.function(patina_ir::lower::task_rt::AGAIN).is_none() {
                let f = glue.again_fn(&mut m)?;
                m.functions.push(f);
            }
        }
        // Each item's runs, by its kind and its handlers [items-1].
        let mut item_runs: Vec<item_kinds::ItemRun<'_>> = Vec::new();
        for (ci, c) in input.components.iter().enumerate() {
            if !c.is_item() || c.handlers.is_empty() {
                continue;
            }
            let mut run = item_kinds::ItemRun {
                component: ci,
                kind: format!("{}:{}", input.key_ns, decls::snake(&c.name)),
                equipped: None,
                unequipped: None,
                load: None,
            };
            for (hi, h) in c.handlers.iter().enumerate() {
                let Some(label) = labels.get(&(ci, BodyRef::Handler(hi))) else {
                    continue;
                };
                let slot = match h.event.as_str() {
                    "equipped" => &mut run.equipped,
                    "unequipped" => &mut run.unequipped,
                    "load" => &mut run.load,
                    _ => continue,
                };
                *slot = Some((h, *label));
            }
            item_runs.push(run);
        }
        if !item_runs.is_empty() {
            if !self.resolved.item_scopes {
                return Err("this engine runs no item's code: its contract lacks item scopes (`features.item_scopes`)".into());
            }
            for run in &item_runs {
                let f = glue.item_dispatch_fn(
                    &mut m,
                    run,
                    &frames,
                    input.prelude,
                    &self.resolved.asset_registries,
                )?;
                m.functions.push(f);
            }
        }
        if !dispatches.is_empty()
            || !requests.is_empty()
            || !closes.is_empty()
            || !item_runs.is_empty()
        {
            for d in &dispatches {
                let f = glue.dispatch(&mut m, d, &frames)?;
                m.functions.push(f);
                // A placed thing's event: heard on every entity that has the
                // component, found as a query for it finds them.
                if matches!(d.event, DispatchEvent::From(..)) {
                    let c = &input.components[d.component];
                    let query = patina_ir::query_component_entry(&c.name);
                    if m.function(&query).is_none() {
                        let f = Glue::query_component_fn(&mut m, &c.name, part_id(c));
                        m.functions.push(f);
                    }
                    if m.function(calling::FIND).is_none() {
                        let find = glue.query_find_fn(&mut m)?;
                        m.functions.push(find);
                    }
                    m.functions.push(glue.dispatch_everywhere(d, &frames));
                }
            }
            if !dispatches.is_empty() {
                let fp = glue.find_player_fn(&mut m)?;
                m.functions.push(fp);
            }
            let sys =
                glue.entity_system(&mut m, &dispatches, &requests, &closes, &frames, &item_runs)?;
            // A world's screen closing is heard on the world's carrier.
            if calls(&sys.body, world::WORLD_CARRIER) && m.function(world::WORLD_CARRIER).is_none()
            {
                let f = glue.world_carrier_fn(&mut m)?;
                m.functions.push(f);
            }
            system_fns.push(sys.name.clone());
            m.functions.push(sys);
            systems.push(SystemDecl {
                name: SYSTEM_ENTITY.into(),
                read_set: vec![],
                write_set: vec![],
                components: all_parts.clone(),
                writes: all_writes.clone(),
            });
            // The engine fills the system's inbox with the events it handles.
            // And it says exactly what it hears (declarations v15): its script
            // events by key, and each entity-event kind for the entities carrying
            // the component that handles it. The rows are built beside the kinds,
            // so a kind the system declares is always in a row.
            let mut entity_kinds = 0u64;
            let mut host_kinds = 0u64;
            if !requests.is_empty() {
                let bit = self
                    .resolved
                    .request_event
                    .ok_or("this engine delivers no requests to handlers")?;
                host_kinds |= 1 << bit;
            }
            if let (false, Some((_, bit))) = (closes.is_empty(), self.resolved.screen_closed) {
                host_kinds |= 1 << bit;
            }
            let mut scope = decls::HandlerScope::default();
            for d in &dispatches {
                let kind = match &d.event {
                    DispatchEvent::Use => 1 << self.resolved.interacted_bit,
                    DispatchEvent::Touch => match self.resolved.touch_event {
                        Some(t) => 1 << t.1,
                        None => 0,
                    },
                    DispatchEvent::Given => match self.resolved.given_event {
                        Some(g) => 1 << g.1,
                        None => 0,
                    },
                    DispatchEvent::PickedUp => match self.resolved.picked_up_event {
                        Some(g) => 1 << g.1,
                        None => 0,
                    },
                    DispatchEvent::Killed => match self.resolved.killed_event {
                        Some(g) => 1 << g.1,
                        None => 0,
                    },
                    // Bits past 32 (E16): the entity kinds are a u64.
                    DispatchEvent::Crafted => match self.resolved.crafted_event {
                        Some(g) => 1 << g.1,
                        None => 0,
                    },
                    DispatchEvent::BlockPlaced => match self.resolved.block_placed_event {
                        Some(g) => 1 << g.1,
                        None => 0,
                    },
                    DispatchEvent::BlockBroken => match self.resolved.block_broken_event {
                        Some(g) => 1 << g.1,
                        None => 0,
                    },
                    DispatchEvent::ZoneEntered => match self.resolved.zone_entered_event {
                        Some(g) => 1 << g.1,
                        None => 0,
                    },
                    DispatchEvent::ZoneLeft => match self.resolved.zone_left_event {
                        Some(g) => 1 << g.1,
                        None => 0,
                    },
                    DispatchEvent::SettingsChanged => match self.resolved.settings_changed_event {
                        Some(g) => 1 << g.1,
                        None => 0,
                    },
                    DispatchEvent::ActivityChanged => match self.resolved.activity_changed_event {
                        Some(g) => 1 << g.1,
                        None => 0,
                    },
                    DispatchEvent::TargetChanged => match self.resolved.target_changed_event {
                        Some(g) => 1 << g.1,
                        None => 0,
                    },
                    DispatchEvent::Script(key) | DispatchEvent::From(key, _) => {
                        let bit = self
                            .resolved
                            .script_event
                            .ok_or("this engine delivers no script events to handlers")?;
                        host_kinds |= 1 << bit;
                        // Its raises may arrive summed [rung 13, E4].
                        if glue.summed_keys.contains(key) {
                            let summed = self.resolved.script_event_summed.ok_or(
                                "this engine has no summed raises (feature `summed_raises`)",
                            )?;
                            host_kinds |= 1 << summed;
                        }
                        if !scope.script_events.contains(key) {
                            scope.script_events.push(key.clone());
                        }
                        continue;
                    }
                    // A component's catch-up is heard by its own host bit (33), and
                    // only its own mod hears it [B5; catchup-countdown].
                    DispatchEvent::CatchUp => {
                        let (_, bit, _) = self
                            .resolved
                            .component_catch_up
                            .ok_or("this engine delivers no component catch-ups")?;
                        host_kinds |= 1 << bit;
                        continue;
                    }
                    // A trait's event is heard by `Entity.trait_event`'s bit, its key
                    // named in the scope [crossmod-1 E1]: the script events' bit on an
                    // engine before `host_kinds_wide`, a bit of its own (32) with it,
                    // where the script events' bit never wakes a trait handler.
                    DispatchEvent::Trait(key) => {
                        let bit = self
                            .resolved
                            .trait_event
                            .map(|(_, bit)| bit)
                            .ok_or("this engine delivers no trait's event to handlers")?;
                        host_kinds |= 1 << bit;
                        if !scope.script_events.contains(key) {
                            scope.script_events.push(key.clone());
                        }
                        continue;
                    }
                    DispatchEvent::Arrived => match self.resolved.arrived {
                        Some((_, bit, _, _)) => 1 << bit,
                        None => 0,
                    },
                    DispatchEvent::Vital(vital) => self
                        .resolved
                        .vitals_events
                        .iter()
                        .find(|v| v.0 == *vital)
                        .map_or(0, |v| 1 << v.2),
                };
                entity_kinds |= kind;
                let logical = decls::snake(&input.components[d.component].name);
                match scope.entity.iter_mut().find(|(c, _)| *c == logical) {
                    Some((_, kinds)) => *kinds |= kind,
                    None => scope.entity.push((logical, kind)),
                }
            }
            scope.entity.sort();
            // Item scopes: the equip events of each item's stacks, whoever holds
            // them, by its base component's key [items-1].
            for run in &item_runs {
                let c = &input.components[run.component];
                let mut kinds = 0u64;
                if run.equipped.is_some() || run.load.is_some() {
                    kinds |= 1 << self.resolved.equipped_bit;
                }
                if run.unequipped.is_some() {
                    kinds |= 1 << self.resolved.unequipped_bit;
                }
                entity_kinds |= kinds;
                scope
                    .items
                    .push((item_kinds::item_parts(c)[0].key(input.key_ns), kinds));
            }
            handlers.push(HandlerDecl {
                system: SYSTEM_ENTITY.into(),
                entity_kinds,
                host_kinds,
                scope: Some(scope),
            });
        }
        // Timers [T5]: the engine keeps each one's time, and one system of the mod
        // runs the ones that are due ([`timers`]).
        let mut timer_decls: Vec<decls::TimerDecl> = Vec::new();
        if glue.timers.is_some() {
            let mut all: Vec<timers::Timer> = Vec::new();
            for (ci, c) in input.components.iter().enumerate() {
                // A block's timers are the engine's block timers [B4].
                if c.is_block() {
                    continue;
                }
                for f in &c.fns {
                    let (Some(hi), Some(run)) = (f.timer, m.function(&f.qualified)) else {
                        continue;
                    };
                    let name = c.handlers[hi].qualified.clone();
                    let id = timers::timer_id(&name);
                    if let Some(other) = all.iter().find(|t| t.id == id) {
                        return Err(format!(
                            "the timers `{}` and `{name}` come to the same number: write one of the intervals another way",
                            other.name
                        ));
                    }
                    all.push(timers::Timer {
                        component: ci,
                        id,
                        name,
                        run: f.qualified.clone(),
                        reach: reach(input.components, ci),
                        decl: run.decl,
                        at: first_pos(&run.body),
                        starts: c.handlers[hi].every.as_deref() == Some("start"),
                        limited: timers::reaches(
                            &m,
                            &f.qualified,
                            &[calling::FIND, calling::POSITION, calling::OWNER],
                        ),
                    });
                }
            }
            if !all.is_empty() {
                let bad = glue.timer_bad_fn(&mut m)?;
                m.functions.push(bad);
                for t in &all {
                    let f = glue.timer_fn(&mut m, t, &frames)?;
                    m.functions.push(f);
                }
                let sys = glue.timer_system(&mut m, &all, &frames)?;
                system_fns.push(sys.name.clone());
                m.functions.push(sys);
                systems.push(SystemDecl {
                    name: timers::SYSTEM_TIMERS.into(),
                    read_set: vec![],
                    write_set: vec![],
                    components: all_parts.clone(),
                    writes: all_writes.clone(),
                });
                timer_decls = all
                    .iter()
                    .map(|t| decls::TimerDecl {
                        id: t.id,
                        component: frames[t.component].parts[0].key(input.key_ns),
                        name: t.name.clone(),
                        line: t.decl.map_or(0, |p| p.line),
                    })
                    .collect();
            }
        }
        // `me.<item>` in client code: the item's synced vars as the local player's
        // machine shows them [items-1, R12.3].
        for (ci, c) in input.components.iter().enumerate() {
            let name = patina_ir::lower::held_item_name(ci);
            if c.is_item()
                && m.function(&name).is_none()
                && m.functions.iter().any(|f| calls(&f.body, &name))
            {
                let f = glue.held_item_fn(
                    &mut m,
                    ci,
                    &frames,
                    input.prelude,
                    &self.resolved.asset_registries,
                )?;
                m.functions.push(f);
            }
        }
        // A match on what an entity is asks whether it is a player's body.
        if m.function(patina_ir::PLAYER_OF).is_none()
            && m.functions
                .iter()
                .any(|f| calls(&f.body, patina_ir::PLAYER_OF))
        {
            let fp = glue.find_player_fn(&mut m)?;
            m.functions.push(fp);
        }
        // Upgrades: one function per component with `upgrade(old)`, which the
        // engine calls through `plugin-calls` [O5].
        // A component whose older releases saved an optional of a niche by its value
        // has one too, which carries a saved none as `None` [R9-4].
        let ups: Vec<upgrade::Upgrade<'_>> = input
            .components
            .iter()
            .enumerate()
            .filter_map(|(component, sig)| {
                let written =
                    sig.upgrade.is_some() && labels.contains_key(&(component, BodyRef::Upgrade));
                let carries = input
                    .niche_carries
                    .get(&component)
                    .map_or(&[][..], Vec::as_slice);
                (written || !carries.is_empty()).then_some(upgrade::Upgrade {
                    component,
                    sig,
                    prelude: input.prelude,
                    written,
                    carries,
                })
            })
            .collect();
        if !ups.is_empty() {
            let ustate = m.global(0);
            glue.upgrades(&mut m, ustate, &frames, &ups)?;
        }
        let upgrade_decls: Vec<(String, u64, bool)> = ups
            .iter()
            .flat_map(|u| {
                let id = upgrade::function_id(input.mod_id, &u.sig.name);
                // Declared to read `Variant` when it reads an enum [versioning-2].
                let variants = u.reads_enums();
                upgrade::upgrade_parts(u.sig)
                    .into_iter()
                    .filter(|p| !p.settings)
                    .map(move |p| (p.local_id, id, variants))
            })
            .collect();
        let mut functions: Vec<decls::FunctionDecl> = ups
            .iter()
            .map(|u| decls::FunctionDecl {
                id: upgrade::function_id(input.mod_id, &u.sig.name),
                name: upgrade::function_name(input.mod_id, &u.sig.name),
                signature: 0,
                reads: vec![],
                writes: vec![],
                predicted: false,
                callers: None,
                domains: decls::FnDomains::None,
            })
            .collect();
        // Predicted handlers [P2]: each a function the engine calls through
        // `plugin-calls`, on the presser's machine and on the server, for the same
        // input tick.
        // A server press [P2]: the engine delivers a press to a mod only as a
        // predicted reaction, so each `on press` without `predicted` gets a relay,
        // a reaction whose whole code is `server { raise the event its handler
        // hears }`. The handler then runs as any event's does, a tick later, in
        // the handler system; on the presser's machine the relay does nothing.
        let mut relays: Vec<(usize, usize, patina_sema::items::HandlerSig)> = Vec::new();
        // An item's plain press runs in its reaction instead, for the stack it names
        // (below) [items-1, R8].
        let mut item_presses: Vec<(usize, usize)> = Vec::new();
        for (ci, c) in input.components.iter().enumerate() {
            for (hi, h) in c.handlers.iter().enumerate() {
                if !self.server_press(c, h) || !labels.contains_key(&(ci, BodyRef::Handler(hi))) {
                    continue;
                }
                if c.is_item() {
                    item_presses.push((ci, hi));
                    continue;
                }
                let mut sig = h.clone();
                sig.qualified = format!("{}#relay", h.qualified);
                sig.predicted = Some(h.event_range);
                // A release whose handler names `held` is given it, as the
                // predicted one is, and its relay raises it as the event's value
                // [items-screens-1]; every other relay is given nothing.
                let held = (Some(h.event_id) == self.resolved.release_event && h.params.len() == 1)
                    .then(|| h.params[0].ty);
                if held.is_none() {
                    sig.params.clear();
                }
                let event = relay_event(c, h);
                // The event's name is the end of the name its handler listens
                // for (`<mod>:<event>`), which the module holds already: one
                // text for both.
                let listened = format!("{}:{event}", input.key_ns);
                let data = m.data(listened.as_bytes().to_vec());
                let skip = (listened.len() - event.len()) as i32;
                let mut relay_params = vec![
                    patina_ir::ValTy::I32,
                    patina_ir::ValTy::I64,
                    patina_ir::ValTy::I64,
                ];
                if held.is_some() {
                    relay_params.push(patina_ir::ValTy::F64);
                }
                let mut b =
                    patina_ir::build::FnBuilder::new(sig.qualified.clone(), relay_params, vec![]);
                let id = b.param(2);
                let on = b.call_fn(
                    patina_ir::lower::SERVER_BEGIN,
                    vec![],
                    &[patina_ir::ValTy::I32],
                )[0];
                b.if_(patina_ir::Operand::Local(on), |b| {
                    let name = b.bin32(
                        patina_ir::BinOp::Add,
                        patina_ir::Operand::Data(data),
                        patina_ir::Operand::I32(skip),
                    );
                    match held {
                        // The time held, as the event's one value.
                        Some(ty) => {
                            let vals = [b.param(3)];
                            let size = wire::room(ty, &vals, &mut 0, &mut Vec::new());
                            let buf = b.call_fn(
                                patina_ir::runtime::ALLOC,
                                vec![patina_ir::Operand::I32(size), patina_ir::Operand::I32(8)],
                                &[patina_ir::ValTy::I32],
                            )[0];
                            let q = b.set(
                                patina_ir::ValTy::I32,
                                patina_ir::Expr::Op(patina_ir::Operand::Local(buf)),
                            );
                            wire::encode(b, ty, &vals, &mut 0, q);
                            b.call_fn(
                                glue_ext::EMIT_WITH,
                                vec![
                                    patina_ir::Operand::Local(id),
                                    patina_ir::Operand::Local(name),
                                    patina_ir::Operand::I32(event.len() as i32),
                                    patina_ir::Operand::I32(0),
                                    patina_ir::Operand::Local(buf),
                                    patina_ir::Operand::I32(size),
                                ],
                                &[],
                            );
                        }
                        None => {
                            b.call_fn(
                                glue_ext::EMIT,
                                vec![
                                    patina_ir::Operand::Local(id),
                                    patina_ir::Operand::Local(name),
                                    patina_ir::Operand::I32(event.len() as i32),
                                    patina_ir::Operand::I32(0),
                                ],
                                &[],
                            );
                        }
                    }
                    b.call_fn(patina_ir::lower::SERVER_END, vec![], &[]);
                });
                b.ret(vec![]);
                m.functions.push(b.finish());
                relays.push((ci, hi, sig));
            }
        }
        if calling::calls(&m, glue_ext::EMIT_WITH) && m.function(glue_ext::EMIT_WITH).is_none() {
            let f = glue.emit_with(&mut m)?;
            m.functions.push(f);
        }
        if calling::calls(&m, glue_ext::EMIT) && m.function(glue_ext::EMIT).is_none() {
            let f = glue.emit(&mut m)?;
            m.functions.push(f);
        }
        let mut preds: Vec<predicted::Handler<'_>> = Vec::new();
        for (ci, hi, sig) in &relays {
            preds.push(predicted::Handler {
                component: *ci,
                index: *hi,
                comp: &input.components[*ci],
                sig,
                // It reads and changes nothing of the body's.
                reach: Vec::new(),
                item_defaults: Vec::new(),
                server_only: false,
            });
        }
        for &(ci, hi) in &item_presses {
            let c = &input.components[ci];
            preds.push(predicted::Handler {
                component: ci,
                index: hi,
                comp: c,
                sig: &c.handlers[hi],
                reach: Vec::new(),
                item_defaults: item_kinds::item_defaults(
                    c,
                    input.prelude,
                    &self.resolved.asset_registries,
                    self.text_form(input.key_ns).as_ref(),
                )?,
                server_only: true,
            });
        }
        for (ci, c) in input.components.iter().enumerate() {
            for (hi, h) in c.handlers.iter().enumerate() {
                let input_event = Some(h.event_id) == self.resolved.press_event
                    || Some(h.event_id) == self.resolved.release_event;
                let ended =
                    h.script.is_none() && Some(h.event_id) == self.resolved.motion_ended_event;
                if h.predicted.is_some()
                    && ((h.action.is_some() && input_event) || ended)
                    && labels.contains_key(&(ci, BodyRef::Handler(hi)))
                {
                    preds.push(predicted::Handler {
                        component: ci,
                        index: hi,
                        comp: c,
                        sig: h,
                        // An item's frame comes from its stack, not the body.
                        reach: if c.is_item() {
                            Vec::new()
                        } else {
                            reach(input.components, ci)
                        },
                        item_defaults: if c.is_item() {
                            item_kinds::item_defaults(
                                c,
                                input.prelude,
                                &self.resolved.asset_registries,
                                self.text_form(input.key_ns).as_ref(),
                            )?
                        } else {
                            Vec::new()
                        },
                        server_only: false,
                    });
                }
            }
        }
        let rate = (
            format!("manifold:world/world-time@{}", self.resolved.version),
            "tick-rate".to_string(),
        );
        let mut pred_entries: Vec<(u64, String)> = Vec::new();
        let mut pred_decls: Vec<decls::PredictedDecl> = Vec::new();
        let mut replicated: Vec<String> = Vec::new();
        for p in &preds {
            let f = glue.predicted_entry(&mut m, pred_global, &frames, p, &rate)?;
            m.functions.push(f);
            let id = predicted::function_id(input.mod_id, p.sig);
            pred_entries.push((id, predicted::entry_name(p.sig)));
            functions.push(decls::FunctionDecl {
                id,
                name: predicted::function_name(input.mod_id, p.sig),
                signature: 0,
                reads: all_parts.clone(),
                writes: all_writes.clone(),
                predicted: true,
                callers: None,
                domains: decls::FnDomains::System,
            });
            for &c in &p.reach {
                let s = decls::snake(&input.components[c].name);
                if !replicated.contains(&s) {
                    replicated.push(s);
                }
            }
            // What the player's machine may write outside `server { }`: the synced
            // parts of every component the run reaches on the body, its own first
            // (the frames it loads; predicted code changes a needed component's
            // synced vars through its functions) [P3].
            let synced = |c: &ComponentSig| -> Vec<String> {
                parts(c)
                    .iter()
                    .filter(|x| !x.settings && x.audience != patina_sema::Audience::Server)
                    .map(|x| x.local_id.clone())
                    .collect()
            };
            let ps = parts(p.comp);
            let mut writes: Vec<String> = Vec::new();
            for &c in &p.reach {
                for local in synced(&input.components[c]) {
                    if !writes.contains(&local) {
                        writes.push(local);
                    }
                }
            }
            // The part that says the handler applies is the component's own.
            // A relay's component may have nothing the player's machine has: its
            // base part then says the handler applies, on the server, where it
            // does all it does.
            let relay = p.sig.qualified.ends_with("#relay");
            if p.comp.is_item() {
                if !self.resolved.item_predicted {
                    return Err(format!(
                        "this engine runs no predicted item handler (`{}`): its contract lacks `features.item_predicted`",
                        p.comp.name
                    ));
                }
                pred_decls.push(decls::PredictedDecl {
                    function: id,
                    target: format!("{}:{}", input.key_ns, decls::snake(&p.comp.name)),
                    release: Some(p.sig.event_id) == self.resolved.release_event,
                    // The end of a motion the item's own reaction started: the
                    // engine hands it to that item alone (Q42).
                    motion_ended: !p.server_only
                        && Some(p.sig.event_id) == self.resolved.motion_ended_event,
                    action: p.sig.action.clone().unwrap_or_default(),
                    writes: Vec::new(),
                    name: p.sig.display_name(&p.comp.name),
                    item: true,
                });
                continue;
            }
            let target = synced(p.comp)
                .first()
                .cloned()
                .or_else(|| ps.iter().find(|x| x.settings).map(|x| x.local_id.clone()))
                .or_else(|| relay.then(|| decls::snake(&p.comp.name)))
                .ok_or_else(|| {
                    format!(
                        "`{}` has a predicted handler but nothing the player's machine has: give it a `sync` var or a setting",
                        p.comp.name
                    )
                })?;
            pred_decls.push(decls::PredictedDecl {
                function: id,
                target,
                release: Some(p.sig.event_id) == self.resolved.release_event,
                motion_ended: Some(p.sig.event_id) == self.resolved.motion_ended_event,
                action: p.sig.action.clone().unwrap_or_default(),
                writes,
                name: p.sig.display_name(&p.comp.name),
                item: false,
            });
        }
        // A `pub` component whose `pub fn` predicted code in another mod may call (K3)
        // runs it on the presser's machine too, where it reads its settings: its
        // settings part goes there as a predicted handler's reach does [E8;
        // ladder-on-base: base-logic's Cooldown, called from a game's predicted press].
        for c in input.components {
            if c.is_component()
                && c.public
                && c.fns
                    .iter()
                    .any(|f| f.public && input.predictable.contains(&f.qualified))
            {
                let s = decls::snake(&c.name);
                if !replicated.contains(&s) {
                    replicated.push(s);
                }
            }
        }
        // Client code reads the settings of a component it needs [D2], or of one on
        // another entity [D3]: that component's settings part goes to every machine
        // that sees the entity. A body with no summary may read any of its needs'.
        for (ci, c) in input.components.iter().enumerate() {
            if c.client.is_none() {
                continue;
            }
            let bodies: Vec<_> = input
                .access
                .range((ci, BodyRef::Handler(0))..)
                .take_while(|((k, _), _)| *k == ci)
                .map(|(_, a)| a)
                .collect();
            for (ni, other) in input.components.iter().enumerate() {
                if other.client.is_some() || other.settings.is_empty() {
                    continue;
                }
                let needed = c.needs.iter().any(|n| n.component == other.name);
                let read = (bodies.is_empty() && needed)
                    || bodies.iter().any(|a| a.reads_settings(ni as u16));
                let s = decls::snake(&other.name);
                if read && !replicated.contains(&s) {
                    replicated.push(s);
                }
            }
        }
        // Motions [P4]: each struct offering the prelude's `Motion` is a motion
        // kind, its `step` a function the engine calls through `plugin-calls` in
        // its compute-only mode, on both machines.
        let mut motion_kinds: Vec<(String, u64)> = Vec::new();
        let mut motion_entries: Vec<(u64, String)> = Vec::new();
        if let Some(t) = input.prelude.host_trait("Motion").map(usize::from) {
            for s in input
                .prelude
                .structs
                .iter()
                // The mod's own: a dependency's motion is that mod's kind [P4; X1].
                .filter(|s| s.traits.contains(&(t as u16)) && !input.prelude.is_foreign(&s.name))
            {
                let Some(ci) = input
                    .components
                    .iter()
                    .position(|c| c.holder == patina_sema::Holder::Struct(s.ty))
                else {
                    continue;
                };
                let Some(fi) = input.components[ci]
                    .fns
                    .iter()
                    .position(|f| f.name == "step")
                else {
                    continue;
                };
                if !labels.contains_key(&(ci, BodyRef::Fn(fi))) {
                    continue;
                }
                let kind = motion::Kind {
                    name: s.name.clone(),
                    ty: s.ty,
                    step: input.components[ci].fns[fi].qualified.clone(),
                };
                // A step that reads the player's input needs an engine that sends
                // it [P4, revised 2026-12-01]; an older one would hand it zeros.
                if self
                    .bundle
                    .description
                    .features
                    .get(motion::STEP_INPUT_FEATURE)
                    != Some(&true)
                    && m.functions
                        .iter()
                        .any(|f| f.name == kind.step && motion::reads_input(f))
                {
                    return Err(format!(
                        "`{}`'s step reads the player's input (`input.move`, `look`, `rise` or a button), which this engine doesn't send a motion (`{}`): build against an engine that has it",
                        kind.name,
                        motion::STEP_INPUT_FEATURE
                    ));
                }
                let f = glue.motion_entry(&mut m, &kind)?;
                m.functions.push(f);
                let id = kind.function_id(input.mod_id);
                motion_kinds.push((kind.local(), id));
                motion_entries.push((id, kind.entry_name()));
                functions.push(decls::FunctionDecl {
                    id,
                    name: kind.function_name(input.mod_id),
                    signature: 0,
                    reads: vec![],
                    writes: vec![],
                    predicted: true,
                    callers: None,
                    domains: decls::FnDomains::None,
                });
            }
        }
        // `server { }` and `if let … with` reach the host through glue.
        // A predicted entry opens a block of its own (the body's lasting id).
        if !preds.is_empty()
            || m.functions
                .iter()
                .any(|f| calls(&f.body, patina_ir::lower::SERVER_BEGIN))
        {
            for f in glue.server_block_fns(&mut m)? {
                m.functions.push(f);
            }
        }
        for c in 0..frames.len() {
            let name = patina_ir::lower::has_component(&frames[c].component.name);
            if m.function(&name).is_none() && m.functions.iter().any(|f| calls(&f.body, &name)) {
                let f = glue.has_fn(&frames, c);
                m.functions.push(f);
            }
        }
        for c in input.foreign {
            let name = patina_ir::lower::has_component(&c.name);
            if m.function(&name).is_none() && m.functions.iter().any(|f| calls(&f.body, &name)) {
                let f = glue.foreign_has_fn(&mut m, c)?;
                m.functions.push(f);
            }
        }
        // `with Brain`: a part of the engine's an entity may have, which the checker
        // takes as a component [F12]: asked of the engine (`brain.has-brain`).
        for t in &input.prelude.types {
            let name = patina_ir::lower::has_component(&t.name);
            if m.function(&name).is_none()
                && patina_sema::items::host_part(input.prelude, &t.name)
                && m.functions.iter().any(|f| calls(&f.body, &name))
            {
                let f = glue.host_has_fn(&mut m, &t.name)?;
                m.functions.push(f);
            }
        }
        // What the mod's components offer to other mods [X3]: each function a
        // `pub` trait promises is one the host runs for another mod's call, by the
        // trait function's id.
        let offered = offers::offered(input.prelude, input.components, &|c| {
            reach(input.components, c)
        });
        let mut offer_entries: Vec<(u64, String)> = Vec::new();
        // The entries of functions that can fail, which answer a failure marked
        // ([`xcalls::FAILED_BIT`]) [crossmod-1].
        let mut failing_entries: std::collections::BTreeSet<String> = Default::default();
        let mut block_offer_entries: Vec<(u64, String)> = Vec::new();
        // Whether a block type's offered function can fail: only then does the
        // export read a failure's mark [trait-remainders].
        let mut block_fails = false;
        // An item's offers run on a stack, through `plugin-item-calls` [items-1,
        // R12.5].
        let mut item_offer_entries: Vec<(u64, String)> = Vec::new();
        let mut offer_decls: Vec<decls::OfferDecl> = Vec::new();
        let part_id =
            |c: &ComponentSig| type_id(&format!("{}:{}", input.key_ns, decls::snake(&c.name)));
        // What the mod has to do with each trait other mods can name, with the
        // shape of the trait it was built against: the traits it declares, the
        // components that offer one, the traits it asks for or calls through. A
        // search for what offers a trait goes by these, and the host tells a
        // creator when two mods were built against different shapes of one.
        let mut trait_decls: Vec<decls::TraitDecl> = Vec::new();
        for (t, tr) in input.prelude.traits.iter().enumerate() {
            let t = t as u16;
            if input.prelude.publics.contains(&tr.name) && !input.prelude.is_foreign(&tr.name) {
                trait_decls.push(decls::TraitDecl {
                    key: offers::trait_key(input.prelude, t),
                    shape: offers::shape_id(input.prelude, t),
                    role: decls::TraitRole::Declares,
                });
            }
        }
        // A block type's offers are under its offer id [E7]; a glue mod's, under the
        // dependency's component type it names [crossmod-1 G].
        let offer_id = |c: &ComponentSig| -> Result<u64, String> {
            // A glue mod's for a dependency's block type, under that type's offer id,
            // its key as the dependency's surface names it [X3; the owner's
            // decision, 2026-12-05].
            if patina_sema::items::is_glue_block(c) {
                let key = c.glue_for.as_ref().and_then(|g| g.block.as_ref());
                let key = key.ok_or_else(|| format!("`{}` names no block type's key", c.name))?;
                return Ok(blocks::block_offer_id(key));
            }
            if let Some(patina_sema::Ty::Remote(ci)) = c.holder.self_ty()
                && patina_sema::items::is_glue(c)
            {
                // The whole mod's index: the dependencies' components come after
                // the mod's own.
                let dep = usize::from(ci)
                    .checked_sub(input.components.len())
                    .and_then(|i| input.foreign.get(i))
                    .ok_or_else(|| format!("`{}` names no dependency's component", c.name))?;
                let module = dep.foreign.as_deref().unwrap_or_default();
                let ns = input
                    .prelude
                    .key_namespaces
                    .get(module)
                    .map_or(module, String::as_str);
                return Ok(xcalls::component_type(ns, &dep.name));
            }
            // An item's are under its item component's offer id: `<key>#item`
            // [items-1, R12.5].
            if c.is_item() {
                return Ok(type_id(&format!(
                    "{}:{}#item",
                    input.key_ns,
                    decls::snake(&c.name)
                )));
            }
            if !c.is_block() {
                return Ok(part_id(c));
            }
            let def = c.block.as_ref().and_then(|b| b.def.as_ref());
            let def = def.ok_or_else(|| format!("the block `{}` has no definition", c.name))?;
            Ok(blocks::block_offer_id(&def.key))
        };
        for c in input.components.iter().filter(|c| {
            c.is_component() || c.is_block() || c.is_item() || patina_sema::items::is_glue(c)
        }) {
            for &(t, _) in &c.offers {
                if offers::crosses(input.prelude, t) {
                    trait_decls.push(decls::TraitDecl {
                        key: offers::trait_key(input.prelude, t),
                        shape: offers::shape_id(input.prelude, t),
                        role: decls::TraitRole::Offers(offer_id(c)?),
                    });
                }
            }
        }
        for &t in &traits_used {
            trait_decls.push(decls::TraitDecl {
                key: offers::trait_key(input.prelude, t),
                shape: offers::shape_id(input.prelude, t),
                role: decls::TraitRole::Uses,
            });
        }
        for o in &offered {
            let tr = &input.prelude.traits[o.trait_id as usize];
            let tf = &tr.fns[o.method];
            let fi = input.components[o.component]
                .fns
                .iter()
                .position(|f| std::ptr::eq(f, o.func));
            let access = fi.and_then(|fi| input.access.get(&(o.component, BodyRef::Fn(fi))));
            let id = offers::function_id(input.mod_id, &o.func.qualified);
            // A block type's: called on one of its cells, through its own export.
            let f = if o.comp.is_block() {
                let f = glue.block_offer_entry(&mut m, o, input.prelude, &frames)?;
                block_offer_entries.push((id, f.name.clone()));
                block_fails |= tf.fails.is_some();
                f
            } else if o.comp.is_item() {
                // An item's: called on one of its stacks, through its own export
                // [items-1, R12.5].
                if !self.resolved.item_offers {
                    return Err(format!(
                        "this engine calls no trait on an item's stacks (`{}`): its contract lacks `features.item_offers`",
                        o.comp.name
                    ));
                }
                let kind = format!("{}:{}", input.key_ns, decls::snake(&o.comp.name));
                let defaults = item_kinds::item_defaults(
                    o.comp,
                    input.prelude,
                    &self.resolved.asset_registries,
                    self.text_form(input.key_ns).as_ref(),
                )?;
                let f =
                    glue.item_offer_entry(&mut m, o, input.prelude, &frames, &kind, &defaults)?;
                item_offer_entries.push((id, f.name.clone()));
                f
            } else if patina_sema::items::is_glue_block(o.comp) {
                // A glue mod's for a dependency's block type: called on one of its
                // cells, through the mod's block export [X3; the owner's decision,
                // 2026-12-05].
                let f = glue.glue_block_offer_entry(o, input.prelude)?;
                block_offer_entries.push((id, f.name.clone()));
                block_fails |= tf.fails.is_some();
                f
            } else if patina_sema::items::is_glue(o.comp) {
                let f = glue.glue_offer_entry(&mut m, o, input.prelude)?;
                offer_entries.push((id, f.name.clone()));
                f
            } else {
                let f = glue.offer_entry(&mut m, &frames, o, input.prelude, access)?;
                offer_entries.push((id, f.name.clone()));
                f
            };
            // One that can fail answers its failure marked [crossmod-1].
            if tf.fails.is_some()
                && !o.comp.is_block()
                && !o.comp.is_item()
                && !patina_sema::items::is_glue_block(o.comp)
            {
                failing_entries.insert(f.name.clone());
            }
            m.functions.push(f);
            // What it declares it reads and writes: the parts its entry loads and
            // writes back, when its code stays on its own entity; every part of
            // the mod when it can reach further (the host stages for the run what
            // its declaration says, and a read outside it fails).
            let (reads, writes) = match access {
                // A glue mod's function holds nothing of its own on the entity: what
                // it does to the dependency's component goes through the host, under
                // that mod's own declarations [crossmod-1 G].
                _ if patina_sema::items::is_glue(o.comp) => (Vec::new(), Vec::new()),
                // An item's state is its stack's, through `amounts`: nothing of an
                // entity's [items-1, R12.5].
                _ if o.comp.is_item() => (Vec::new(), Vec::new()),
                Some(a) if !a.reaches && !a.everything => {
                    let touch = frames::Touch::of(&frames, a);
                    let (mut reads, mut writes) = (Vec::new(), Vec::new());
                    for &c in &o.reach {
                        for (k, part) in frames[c].parts.iter().enumerate() {
                            let id = type_id(&part.key(input.key_ns));
                            // The base part says the entity carries the component.
                            if k == 0 || touch.loads[c] & (1 << k) != 0 {
                                reads.push(id);
                            }
                            if touch.writes[c] & (1 << k) != 0 {
                                writes.push(id);
                            }
                        }
                    }
                    (reads, writes)
                }
                _ => (all_parts.clone(), all_writes.clone()),
            };
            functions.push(decls::FunctionDecl {
                id,
                name: offers::function_name(input.mod_id, &o.func.qualified),
                signature: offers::signature(input.prelude, tf),
                reads,
                writes,
                predicted: false,
                callers: None,
                domains: decls::FnDomains::System,
            });
            offer_decls.push(decls::OfferDecl {
                component: offer_id(o.comp)?,
                method: offers::method_id(
                    offers::owner(input.prelude, o.trait_id),
                    &tr.name,
                    &tf.name,
                ),
                function: id,
            });
        }
        // What the mod's structs offer for a dependency's trait its kinds of data
        // take [K5]: each function under the struct's offer id, run as a free call
        // when the library calls the struct the mod wrote in its data
        // (`calls.call-struct`), the struct's bytes first.
        let struct_offers = offers::struct_offered(input.prelude, input.components);
        let mut offering_structs: Vec<(&str, u16)> = Vec::new();
        for o in &struct_offers {
            let tr = &input.prelude.traits[o.trait_id as usize];
            let tf = &tr.fns[o.method];
            let offer = offers::struct_offer_id(&format!("{}::{}", input.key_ns, o.strukt.name));
            if !offering_structs.contains(&(o.strukt.name.as_str(), o.trait_id)) {
                offering_structs.push((o.strukt.name.as_str(), o.trait_id));
                trait_decls.push(decls::TraitDecl {
                    key: offers::trait_key(input.prelude, o.trait_id),
                    shape: offers::shape_id(input.prelude, o.trait_id),
                    role: decls::TraitRole::Offers(offer),
                });
            }
            let id = offers::function_id(input.mod_id, &o.func.qualified);
            if functions.iter().any(|d| d.id == id) {
                continue;
            }
            let f = glue.struct_offer_entry(o, input.prelude)?;
            offer_entries.push((id, f.name.clone()));
            if tf.fails.is_some() {
                failing_entries.insert(f.name.clone());
            }
            m.functions.push(f);
            let fi = o.comp.fns.iter().position(|f| std::ptr::eq(f, o.func));
            let access = fi.and_then(|fi| input.access.get(&(o.component, BodyRef::Fn(fi))));
            // A struct holds nothing on an entity: a function that reaches no
            // component touches no part.
            let (reads, writes) = match access {
                Some(a) if !a.reaches && !a.everything => (Vec::new(), Vec::new()),
                _ => (all_parts.clone(), all_writes.clone()),
            };
            functions.push(decls::FunctionDecl {
                id,
                name: offers::function_name(input.mod_id, &o.func.qualified),
                signature: offers::signature(input.prelude, tf),
                reads,
                writes,
                predicted: false,
                // A trait's offer is called through the trait, by any mod [K5].
                callers: None,
                domains: decls::FnDomains::System,
            });
            offer_decls.push(decls::OfferDecl {
                component: offer,
                method: offers::method_id(
                    offers::owner(input.prelude, o.trait_id),
                    &tr.name,
                    &tf.name,
                ),
                function: id,
            });
        }
        if !struct_offers.is_empty() {
            // The decoders and skip functions what a struct holds asks for.
            data_fns(&mut m, &glue, input.prelude)?;
        }
        // Each `Script` the mod's data names in a dependency's struct: the world
        // component's function, offered under the script's key (`<mod>::<name>`)
        // for the dependency's `calls.call-script`. It computes only, so it declares
        // no write, and any mod reaches it, as a struct's offer [Q1; the owner's
        // decision, 2026-12-05].
        let scripts =
            patina_sema::data::script_targets(&input.prelude.scripts_offered, input.components);
        if !scripts.is_empty() && !glue.resolved.script_calls {
            return Err(format!(
                "the mod's data names `{}` in a dependency's struct, which the dependency calls through the engine, and this engine can't (`features.script_calls`): build against an engine that has it",
                scripts[0].0
            ));
        }
        for (written, ci, fi) in &scripts {
            let c = &input.components[*ci];
            let getter = patina_sema::brains::world_hook_name(&c.name, &c.fns[*fi].name);
            let qualified = offers::script_fn_name(written);
            let id = offers::function_id(input.mod_id, &qualified);
            if functions.iter().any(|d| d.id == id) {
                continue;
            }
            let f = glue.script_offer_entry(&frames, written, &getter);
            offer_entries.push((id, f.name.clone()));
            m.functions.push(f);
            functions.push(decls::FunctionDecl {
                id,
                name: offers::function_name(input.mod_id, &qualified),
                signature: offers::script_shape(),
                reads: all_parts.clone(),
                writes: Vec::new(),
                predicted: false,
                callers: None,
                // A script computes only [Q1]: it may look at the world, never
                // change it.
                domains: decls::FnDomains::Read,
            });
            offer_decls.push(decls::OfferDecl {
                component: offers::script_offer_id(&format!("{}::{written}", input.mod_id)),
                method: offers::script_shape(),
                function: id,
            });
        }
        // The `pub fn`s of the mod's own `pub` components: what a dependent's code
        // calls on an entity, through the host, by the function's id [X4; rung 13].
        // One a trait's offer runs already is declared once. An `internal fn` is
        // declared too, its callers its own mod alone, where the engine reads a
        // function's callers (`internal_fns`, declarations v18): the host may call
        // it and refuses any other mod. On an engine without it, it isn't declared:
        // no other mod can reach it, the host neither.
        {
            let key = |a: u16| glue.amount_key(&format!("#{a}")).unwrap_or_default();
            let callers_read = self.reads_callers();
            for (ci, c) in input.components.iter().enumerate() {
                if !c.is_component() || !c.public {
                    continue;
                }
                for (fi, f) in c.fns.iter().enumerate() {
                    let id = offers::function_id(input.mod_id, &f.qualified);
                    let internal = f.internal && callers_read;
                    let as_pub = patina_sema::items::FnSig {
                        public: f.public || internal,
                        ..f.clone()
                    };
                    if !xcalls::callable(input.prelude, c, &as_pub)
                        || functions.iter().any(|d| d.id == id)
                    {
                        continue;
                    }
                    let access = input.access.get(&(ci, BodyRef::Fn(fi)));
                    let creach = reach(input.components, ci);
                    let e = glue.component_fn_entry(
                        &mut m,
                        &frames,
                        &creach,
                        f,
                        access,
                        input.predictable.contains(&f.qualified),
                    )?;
                    if f.fails.is_some() {
                        failing_entries.insert(e.name.clone());
                    }
                    offer_entries.push((id, e.name.clone()));
                    m.functions.push(e);
                    let (reads, writes) = match access {
                        Some(a) if !a.reaches && !a.everything => {
                            let touch = frames::Touch::of(&frames, a);
                            let (mut reads, mut writes) = (Vec::new(), Vec::new());
                            for &c in &creach {
                                for (k, part) in frames[c].parts.iter().enumerate() {
                                    let id = type_id(&part.key(input.key_ns));
                                    if k == 0 || touch.loads[c] & (1 << k) != 0 {
                                        reads.push(id);
                                    }
                                    if touch.writes[c] & (1 << k) != 0 {
                                        writes.push(id);
                                    }
                                }
                            }
                            (reads, writes)
                        }
                        _ => (all_parts.clone(), all_writes.clone()),
                    };
                    functions.push(decls::FunctionDecl {
                        id,
                        name: offers::function_name(input.mod_id, &f.qualified),
                        signature: xcalls::signature(input.prelude, f, &key),
                        reads,
                        writes,
                        predicted: input.predictable.contains(&f.qualified),
                        callers: internal.then(Vec::new),
                        domains: decls::FnDomains::System,
                    });
                }
            }
        }
        // The `pub fn`s of the mod's `extend` blocks on an entity's type: what a
        // dependent calls as a free function, its receiver first, running as this
        // mod (base's motion shortcuts) [K2c; base-lib-4, Q8]; and on a value that
        // crosses as its bytes, a struct's or a place's (X4 batch).
        {
            let key = |a: u16| glue.amount_key(&format!("#{a}")).unwrap_or_default();
            for c in input.components.iter() {
                let patina_sema::items::Holder::Extend(ty) = c.holder else {
                    continue;
                };
                if !input.prelude.extend_receiver_crosses(ty) {
                    continue;
                }
                for f in &c.fns {
                    let id = offers::function_id(input.mod_id, &f.qualified);
                    if !xcalls::callable(input.prelude, c, f)
                        || functions.iter().any(|d| d.id == id)
                    {
                        continue;
                    }
                    let e = glue.free_fn_entry(f, ty)?;
                    offer_entries.push((id, e.name.clone()));
                    m.functions.push(e);
                    functions.push(decls::FunctionDecl {
                        id,
                        name: offers::function_name(input.mod_id, &f.qualified),
                        signature: xcalls::signature(input.prelude, f, &key),
                        reads: all_parts.clone(),
                        writes: all_writes.clone(),
                        predicted: input.predictable.contains(&f.qualified),
                        // A dependency's free function: any mod that lists it [K2c].
                        callers: None,
                        domains: decls::FnDomains::System,
                    });
                }
            }
        }
        // A trait value a call between mods carries, as bytes again when a data row
        // decoded it (`codec::DATA_BYTES`): the calls' and offers' glue above asks for
        // it after the bodies' data functions were made [lists-seams S3].
        if !calling::called_with_prefix(&m, codec::DATA_BYTES).is_empty() {
            data_fns(&mut m, &glue, input.prelude)?;
        }
        // A `pub fn` that waits hands its task to the host [crossmod-1 W].
        if calling::calls(&m, xcalls::WAIT_IN) && m.function(xcalls::WAIT_IN).is_none() {
            let f = glue.wait_in_fn(&mut m)?;
            m.functions.push(f);
        }
        // A creature's hooks [H2 to H5]: each an entry the engine calls through
        // `plugin-calls`, declared with what it reads and writes (E1).
        let mut hook_entries: Vec<(u64, String)> = Vec::new();
        let mut hook_decls: Vec<decls::BrainHookRow> = Vec::new();
        let other = self
            .hooks
            .fail_codes
            .iter()
            .position(|c| c == "other")
            .ok_or("the host's fail codes have no `other`")? as u16;
        for h in &hooks {
            let access = input.access.get(&(h.component, h.body));
            // A world component's hook touches nothing of the creature: it calls its
            // function on the world's carrier [H2].
            let hreach = if h.world {
                Vec::new()
            } else {
                reach(input.components, h.component)
            };
            let touch = match access {
                Some(a) => frames::Touch::of(&frames, a),
                None => frames::Touch::all(&frames),
            };
            let (reads, writes) = match access {
                Some(a) if !a.reaches && !a.everything => {
                    let (mut reads, mut writes) = (Vec::new(), Vec::new());
                    for &c in &hreach {
                        for (k, part) in frames[c].parts.iter().enumerate() {
                            let id = type_id(&part.key(input.key_ns));
                            if k == 0 || touch.loads[c] & (1 << k) != 0 {
                                reads.push(id);
                            }
                            if touch.writes[c] & (1 << k) != 0 {
                                writes.push(id);
                            }
                        }
                    }
                    (reads, writes)
                }
                _ => (all_parts.clone(), all_writes.clone()),
            };
            let cx = hooks::EntryCx {
                frames: &frames,
                reach: hreach,
                touch,
                state,
                sites: &hook_sites,
                other,
            };
            for &part in h.parts() {
                let f = match part {
                    hooks::Part::Hook => glue.hook_entry(&mut m, h, &cx)?,
                    _ => glue.task_entry(&mut m, h, &cx, part)?,
                };
                let id = h.function_id(input.mod_id, part);
                hook_entries.push((id, f.name.clone()));
                m.functions.push(f);
                functions.push(decls::FunctionDecl {
                    id,
                    name: h.function_name(input.mod_id, part),
                    signature: 0,
                    reads: reads.clone(),
                    writes: writes.clone(),
                    predicted: false,
                    callers: None,
                    // A score, a condition and a target compute only [H3]: they may
                    // look at the world, never change it. A task acts.
                    domains: if h.shape == patina_sema::brains::SlotShape::Task {
                        decls::FnDomains::System
                    } else {
                        decls::FnDomains::Read
                    },
                });
            }
            for name in &h.names {
                hook_decls.push(decls::BrainHookRow {
                    name: name.clone(),
                    shape: h.shape,
                    function: h.function_id(
                        input.mod_id,
                        if h.shape == patina_sema::brains::SlotShape::Task {
                            hooks::Part::Start
                        } else {
                            hooks::Part::Hook
                        },
                    ),
                    resume: (h.shape == patina_sema::brains::SlotShape::Task)
                        .then(|| h.function_id(input.mod_id, hooks::Part::Resume)),
                    stop: (h.shape == patina_sema::brains::SlotShape::Task)
                        .then(|| h.function_id(input.mod_id, hooks::Part::Stop)),
                    // Its component's base part, which an archetype carries when
                    // it has the component (D15).
                    // A world component's: none, so any creature links it.
                    component: decls::parts(h.comp)
                        .first()
                        .filter(|_| !h.world)
                        .map_or(0, |base| decls::type_id(&base.key(input.key_ns))),
                    sites: if h.shape == patina_sema::brains::SlotShape::Task {
                        hook_waits.clone()
                    } else {
                        Vec::new()
                    },
                });
            }
        }
        // The loads of some of a component's parts that the entries above asked
        // for.
        // Client code's one frame system [P6; rung 14].
        let mut frame_runs: Vec<client::FrameRun<'_>> = input
            .components
            .iter()
            .enumerate()
            .filter(|(_, c)| c.client.is_some() && c.foreign.is_none() && c.is_component())
            .flat_map(|(ci, c)| {
                c.handlers
                    .iter()
                    .enumerate()
                    .filter(|(_, h)| h.event == "frame" || h.event == client::DEVICE_CHANGED_EVENT)
                    .map(move |(hi, h)| (ci, hi, h))
            })
            .map(|(ci, hi, h)| client::FrameRun {
                component: ci,
                handler: h,
                reach: reach(input.components, ci),
                access: input.access.get(&(ci, BodyRef::Handler(hi))),
            })
            .collect();
        let mut client_systems = Vec::new();
        let mut client_fns: Vec<String> = Vec::new();
        // Client code's handlers of `sync` events, on the machines the events
        // reach [C9].
        let sync_runs: Vec<client::SyncRun<'_>> = input
            .components
            .iter()
            .enumerate()
            .filter(|(_, c)| c.client.is_some() && c.foreign.is_none() && c.is_component())
            .flat_map(|(ci, c)| {
                c.handlers
                    .iter()
                    .enumerate()
                    .map(move |(hi, h)| (ci, hi, h))
            })
            .filter_map(|(ci, hi, h)| {
                let (comp, ev) = h.script.as_ref()?;
                let synced = input
                    .components
                    .iter()
                    .find(|x| x.name == *comp)
                    .and_then(|x| x.event(ev))
                    .is_some_and(|(_, e)| e.synced.is_some());
                synced.then(|| client::SyncRun {
                    component: ci,
                    handler: h,
                    reach: reach(input.components, ci),
                    key: format!("{}:{}.{ev}", input.key_ns, decls::snake(comp)),
                    access: input.access.get(&(ci, BodyRef::Handler(hi))),
                })
            })
            .collect();
        if !sync_runs.is_empty() {
            let bit = self
                .resolved
                .synced_event
                .ok_or("this engine delivers no synced events to players' machines")?;
            let sys = glue.synced_system(&mut m, &sync_runs, &frames, bit.1)?;
            client_fns.push(sys.name.clone());
            m.functions.push(sys);
            let mut read: Vec<u64> = Vec::new();
            for r in &sync_runs {
                for &c in &r.reach {
                    for p in &frames[c].parts {
                        if decls::part_replicates(&input.components[c], p, &replicated)
                            || decls::client_vars_part(&input.components[c], p)
                        {
                            read.push(type_id(&p.key(input.key_ns)));
                        }
                    }
                }
            }
            read.sort_unstable();
            read.dedup();
            client_systems.push(SystemDecl {
                name: client::SYSTEM_SYNCED.into(),
                // A `sync` event's handler may read `me`, `camera` and `pointer` too: the
                // engine fails a run that reads a resource its system didn't
                // declare (reach-1).
                read_set: client_resources(&m, &glue)?,
                write_set: vec![],
                components: read,
                writes: sync_runs
                    .iter()
                    .flat_map(|r| {
                        let c = &input.components[r.component];
                        frames[r.component]
                            .parts
                            .iter()
                            .filter(move |p| decls::client_vars_part(c, p))
                            .map(|p| type_id(&p.key(input.key_ns)))
                    })
                    .collect(),
            });
            handlers.push(HandlerDecl {
                system: client::SYSTEM_SYNCED.into(),
                entity_kinds: 0,
                host_kinds: 1u64 << bit.0,
                scope: None,
            });
        }
        // Client code's presses and releases, this machine's own, once per input
        // tick [P1, P6; client-team, E2].
        let press_runs: Vec<client::PressRun<'_>> = input
            .components
            .iter()
            .enumerate()
            .filter(|(_, c)| c.client.is_some() && c.foreign.is_none() && c.is_component())
            .flat_map(|(ci, c)| {
                c.handlers
                    .iter()
                    .enumerate()
                    .map(move |(hi, h)| (ci, hi, h))
            })
            .filter_map(|(ci, hi, h)| {
                let press = Some(h.event_id) == self.resolved.press_event;
                let release = Some(h.event_id) == self.resolved.release_event;
                let key = h.action.clone()?;
                (press || release).then(|| client::PressRun {
                    component: ci,
                    handler: h,
                    reach: reach(input.components, ci),
                    key,
                    release,
                    access: input.access.get(&(ci, BodyRef::Handler(hi))),
                })
            })
            .collect();
        if !press_runs.is_empty() {
            if !self
                .bundle
                .description
                .features
                .get("action_states")
                .copied()
                .unwrap_or(false)
            {
                return Err(
                    "this engine publishes no action states to client code (`action_states`, items-screens-1's E2): client code's `on press` isn't built against it"
                        .into(),
                );
            }
            let sys = glue.input_system(&mut m, &press_runs, &frames)?;
            client_fns.push(sys.name.clone());
            m.functions.push(sys);
            add_input_fns(&mut m, &glue)?;
            let mut read: Vec<u64> = Vec::new();
            for r in &press_runs {
                for &c in &r.reach {
                    for p in &frames[c].parts {
                        if decls::part_replicates(&input.components[c], p, &replicated)
                            || decls::client_vars_part(&input.components[c], p)
                        {
                            read.push(type_id(&p.key(input.key_ns)));
                        }
                    }
                }
            }
            read.sort_unstable();
            read.dedup();
            let mut writes: Vec<u64> = press_runs
                .iter()
                .flat_map(|r| {
                    let c = &input.components[r.component];
                    frames[r.component]
                        .parts
                        .iter()
                        .filter(move |p| decls::client_vars_part(c, p))
                        .map(|p| type_id(&p.key(input.key_ns)))
                })
                .collect();
            writes.sort_unstable();
            writes.dedup();
            client_systems.push(SystemDecl {
                name: client::SYSTEM_INPUT.into(),
                read_set: client_resources(&m, &glue)?,
                write_set: vec![],
                components: read,
                writes,
            });
        }
        if !frame_runs.is_empty() {
            if !self
                .bundle
                .description
                .features
                .get("client_surface")
                .copied()
                .unwrap_or(false)
            {
                return Err(
                    "this engine publishes no client surface (`client_surface`, E3): client code isn't built against it"
                        .into(),
                );
            }
            // A change of device is heard before the frame's `on frame` [tier 1].
            frame_runs.sort_by_key(|r| r.handler.event != client::DEVICE_CHANGED_EVENT);
            let dt = frame_runs
                .iter()
                .any(|r| r.handler.event == "frame" && !r.handler.params.is_empty());
            let sys = glue.frame_system(&mut m, &frame_runs, &frames, dt)?;
            client_fns.push(sys.name.clone());
            m.functions.push(sys);
            let mut read: Vec<u64> = Vec::new();
            for r in &frame_runs {
                for &c in &r.reach {
                    for p in &frames[c].parts {
                        if decls::part_replicates(&input.components[c], p, &replicated)
                            || decls::client_vars_part(&input.components[c], p)
                        {
                            read.push(type_id(&p.key(input.key_ns)));
                        }
                    }
                }
            }
            read.sort_unstable();
            read.dedup();
            client_systems.push(SystemDecl {
                name: client::SYSTEM_FRAME.into(),
                read_set: {
                    let mut ids = Vec::new();
                    if dt {
                        ids.push(glue.frame_clock()?);
                    }
                    // `me` reads the local player, `camera` the camera, and
                    // `pointer` the pointer.
                    ids.extend(client_resources(&m, &glue)?);
                    ids.sort_unstable();
                    ids
                },
                write_set: vec![],
                components: read,
                // Each client component's vars, this machine's own (E5).
                writes: frame_runs
                    .iter()
                    .flat_map(|r| {
                        let c = &input.components[r.component];
                        frames[r.component]
                            .parts
                            .iter()
                            .filter(move |p| decls::client_vars_part(c, p))
                            .map(|p| type_id(&p.key(input.key_ns)))
                    })
                    .collect(),
            });
        }
        for f in glue.loads_asked_for(&mut m, &frames)? {
            m.functions.push(f);
        }
        // A mod whose block types or items offer exports `plugin-block-calls` and
        // `plugin-item-calls`, in a world that has `plugin-calls` too.
        let item_calls = !item_offer_entries.is_empty();
        let block_calls = !block_offer_entries.is_empty() || item_calls;
        let engine_calls = !ups.is_empty()
            || !preds.is_empty()
            || !motion_entries.is_empty()
            || !offer_entries.is_empty()
            || !hook_entries.is_empty()
            || block_calls;
        if engine_calls {
            glue.calls_export(
                &mut m,
                &ups,
                &pred_entries,
                &motion_entries,
                &offer_entries,
                &failing_entries,
                &hook_entries,
            )?;
        }
        if block_calls {
            glue.block_calls_export(&mut m, &block_offer_entries, block_fails)?;
            if item_calls {
                glue.item_calls_export(&mut m, &item_offer_entries)?;
            }
        }
        // A failure said in pieces joins them here.
        if calling::calls(&m, glue_ext::FAIL_REFUSED) {
            let f = glue_ext::fail_refused_fn(&mut m);
            glue::add_once(&mut m, f);
        }
        if calling::calls(&m, glue_ext::FAIL_JOINED) {
            glue::add_once(&mut m, glue_ext::fail_joined_fn());
        }
        // Asset settings kept as their dense ids, each made its key when code first
        // reads it (criterion 4's C05): one function for each form and type read (each
        // calls its registry's key glue, made above for every asset setting).
        for rest in calling::called_with_prefix(&m, patina_ir::ASSET_SETTING) {
            let (form, id) = rest.split_once('.').ok_or("an asset setting's form")?;
            let id: u16 = id.parse().map_err(|_| "an asset setting's type")?;
            let glue_name = self
                .kept_asset_glue(id)
                .ok_or_else(|| format!("asset setting `{rest}` names no kept type"))?;
            m.functions.push(codec::asset_setting_fn(
                &format!("{}{rest}", patina_ir::ASSET_SETTING),
                form,
                &glue_name,
            ));
        }
        // The key glue an optional asset setting's resolver calls, which the loop
        // over settings above leaves to what code calls (as its decoder did).
        for registry in calling::called_with_prefix(&m, "patina.host.asset_key.") {
            if m.function(&glue_ext::asset_key_name(&registry)).is_none() {
                let f = glue.asset_key(&mut m, &registry, false)?;
                m.functions.push(f);
            }
        }
        // A mod that reads one kind of data keeps its decoded entries between runs
        // while the kind's revision holds (criterion 4's C06): its heap goes around
        // the kept region. (A mod that reads more kinds decodes them every run.)
        let kinds: Vec<usize> = m
            .functions
            .iter()
            .filter_map(|f| f.name.strip_prefix(patina_ir::DATA_ALL)?.parse().ok())
            .collect();
        let keeps_memory = kinds.len() == 1;
        if let [k] = kinds[..] {
            let heap = runtime::Kept {
                limit: m.global(0),
                lo: m.global(0),
                hi: m.global(0),
            };
            // The revision, the rows, their count and whether they are kept: a place
            // of its own (data alike is shared, so it is told apart by its words).
            let mut cell = format!("\0kept data {k}\0").into_bytes();
            cell.resize(cell.len().next_multiple_of(8) + 24, 0);
            let at = cell.len() as u32 - 24;
            let cell = m.data(cell);
            let kind = input
                .prelude
                .data_kinds
                .get(k)
                .ok_or("a kept kind of data")?;
            let f = glue.data_all_fn(
                &mut m,
                k,
                &kind.registry,
                input.prelude,
                Some((heap, cell, at)),
            )?;
            let name = f.name.clone();
            m.functions.retain(|g| g.name != name);
            m.functions.push(f);
            for f in runtime::kept_functions(heap) {
                let name = f.name.clone();
                m.functions.retain(|g| g.name != name);
                m.functions.push(f);
            }
            // The kind's revision, which the kept read asks first.
            data_fns(&mut m, &glue, input.prelude)?;
        }
        // A run can need more memory than a run may have (a map that grew, a long
        // list or text): the allocator says so in words, at the statement the run
        // is in, instead of a bare trap. `cabi_realloc` keeps its own, which only
        // traps: the host calls it inside a call of its own (D61).
        let has_maps = input.components.iter().any(|c| {
            c.vars
                .iter()
                .any(|v| matches!(v.ty, patina_sema::Ty::Map(_)))
        });
        let said = glue::Glue::text(
            &mut m,
            if has_maps {
                OUT_OF_MEMORY
            } else {
                OUT_OF_MEMORY_PLAIN
            },
        );
        if let Some(f) = m.functions.iter_mut().find(|f| f.name == runtime::ALLOC) {
            say_at_traps(&mut f.body, &said);
        }
        // The run's player follows each call into another mod, and the entries
        // other mods call run as the player each call carries [Q34, Q38].
        glue.carry_run_player(&mut m)?;
        // A press's run finds its presser among the players [Q35].
        if m.function(glue::FIND_PLAYER).is_none()
            && m.functions
                .iter()
                .any(|f| calls(&f.body, glue::FIND_PLAYER))
        {
            let fp = glue.find_player_fn(&mut m)?;
            m.functions.push(fp);
        }
        // Glue added after the host instructions were lowered may fail the run.
        if m.function(glue_ext::FAIL_HERE).is_none() {
            let f = glue.fail_here(&mut m)?;
            m.functions.push(f);
        }
        // The payloads its code encodes and decodes, from what it imports: what is
        // imported after this (the exports' drop of the borrowed resource bundle)
        // carries none.
        let payloads = decls::payload_claims(
            &self.bundle,
            &m.imports,
            &systems.iter().chain(&client_systems).collect::<Vec<_>>(),
        );
        let text_form = self.text_form(input.mod_id);
        let declarations = decls::encode(
            &self.bundle,
            &DeclInput {
                text: text_form.as_ref(),
                payloads: &payloads,
                brain_hooks: &hook_decls,
                brains: m
                    .imports
                    .iter()
                    .any(|i| i.module.starts_with("manifold:entity/brain@")),
                mod_id: input.mod_id,
                components: input.components,
                foreign: input.foreign,
                prelude: input.prelude,
                systems: &systems,
                client_systems: &client_systems,
                handlers: &handlers,
                task_system: task_runs.then_some(tasks::SYSTEM_TASKS),
                wait_sites: &wait_sites,
                persist: input.persist,
                drafts: input.drafts,
                uses: input.uses,
                declared: &input
                    .manifest
                    .map(package::declared_of_mod_toml)
                    .unwrap_or_default(),
                amounts: input.amounts,
                amount_owners: input.amount_owners,
                asset_registries: &self.resolved.asset_registries,
                upgrades: &upgrade_decls,
                functions: &functions,
                offers: &offer_decls,
                traits: &trait_decls,
                method_calls: &declared_methods,
                function_calls: &function_calls,
                predicted: &pred_decls,
                replicated_settings: &replicated,
                motion_kinds: &motion_kinds,
                synced_events: &input
                    .components
                    .iter()
                    .filter(|c| !c.is_block())
                    .flat_map(|c| {
                        c.events.iter().filter_map(move |e| {
                            let audience = match e.synced? {
                                patina_sema::Audience::Owner => 1,
                                _ => 0,
                            };
                            Some((format!("{}.{}", decls::snake(&c.name), e.name), audience))
                        })
                    })
                    .collect::<Vec<_>>(),
                requests: &requests
                    .iter()
                    .map(|r| decls::RequestDecl {
                        component: frames[r.component].parts[0].local_id.clone(),
                        name: r.name().to_string(),
                        max_bytes: requests::max_bytes(r.handler),
                    })
                    .collect::<Vec<_>>(),
                timers: &timer_decls,
                block_timers: &block_timer_decls,
                block_kinds: &input
                    .components
                    .iter()
                    .enumerate()
                    .filter(|(ci, c)| {
                        c.is_block() && !c.settings.is_empty() && input.settings_read.contains(ci)
                    })
                    .filter_map(|(ci, c)| {
                        let def = c.block.as_ref()?.def.as_ref()?;
                        Some((def.key.clone(), ci))
                    })
                    .collect::<Vec<_>>(),
                block_catch_ups: &block_catch_ups,
                component_catch_ups: &dispatches
                    .iter()
                    .filter(|d| d.event == DispatchEvent::CatchUp)
                    .map(|d| frames[d.component].parts[0].key(input.key_ns))
                    .collect::<Vec<_>>(),
                block_events: &block_events,
                timer_system: (!timer_decls.is_empty()).then_some(timers::SYSTEM_TIMERS),
            },
        )?;
        let names: Vec<&str> = system_fns.iter().map(String::as_str).collect();
        let client_names: Vec<&str> = client_fns.iter().map(String::as_str).collect();
        glue.exports(&mut m, declarations.clone(), &names, &client_names)?;
        // The world a run's entity is in, asked in one place for all that read it
        // [O8; reach].
        if m.functions
            .iter()
            .any(|f| calls(&f.body, blocks::HERE_SPACE))
        {
            // No code keeps an entity (only blocks' and client code's runs read the
            // world): every run's is its cell's or the default one, asked of no one.
            let f = match m.functions.iter().any(|f| calls(&f.body, blocks::HERE_SET)) {
                true => glue.here_space_fn(&mut m)?,
                false => glue.here_space_default_fn(),
            };
            m.functions.push(f);
        }
        // Small functions of the mod's source inlined where its source calls them
        // (`patina_ir::opt::inline`): functions that do not wait, outside client code.
        let client_components: Vec<&str> = input
            .components
            .iter()
            .filter(|c| c.client.is_some())
            .map(|c| c.name.as_str())
            .collect();
        let source: std::collections::BTreeSet<String> = input
            .bodies
            .iter()
            .filter(|(_, _, lowered)| lowered.sites_wait.is_empty())
            .map(|(_, _, lowered)| lowered.function.name.clone())
            .filter(|name| {
                name.split_once('.')
                    .is_none_or(|(c, _)| !client_components.contains(&c))
            })
            .collect();
        patina_ir::opt::inline(&mut m, &source, &source);
        // The string functions the code calls, and no others [C02].
        let strings = patina_ir::strings::used(&m.functions);
        m.functions.extend(strings);
        // The maths functions the code calls [P7].
        let maths = patina_ir::maths::used(&mut m);
        m.functions.extend(maths);
        // The map functions the code calls, and no others.
        let maps = patina_ir::maps::used(&m.functions);
        m.functions.extend(maps);
        // The list functions the code calls, and no others [lang-core-2].
        let mut lists = patina_ir::lists::used(&m.functions);
        // Where the heap goes around kept memory, a row goes after a list's rows only
        // when the next allocation is there (criterion 4's C06).
        if keeps_memory {
            for f in &mut lists {
                if f.name == patina_ir::lists::PUSH {
                    *f = patina_ir::lists::kept_push();
                }
            }
        }
        m.functions.extend(lists);

        let core = patina_wasm::assemble(&m, &ASSEMBLY)?;
        // A mod that declares no system exports no `plugin-systems` [rung 15]; a mod
        // with brushes exports `plugin-extensions` [rung 16].
        let worlds = match (
            systems.is_empty() && client_systems.is_empty(),
            !brushes.is_empty(),
        ) {
            (false, false) => Worlds {
                plain: self.world,
                calls: self.world_calls,
                block_calls: self.world_block_calls,
                item_calls: self.world_item_calls,
            },
            (true, false) => self.without_systems,
            (false, true) => self.brushes,
            (true, true) => self.brushes_without_systems,
        };
        let world = match (block_calls, engine_calls) {
            (true, _) if item_calls => worlds.item_calls,
            (true, _) => worlds.block_calls,
            (false, true) => worlds.calls,
            (false, false) => worlds.plain,
        };
        let component = patina_wasm::component::componentize(&core.bytes, &self.resolve, world)?;
        let contract_toml = package::contract_toml(&self.bundle, &component)?;
        let replicated_parts = input
            .components
            .iter()
            .flat_map(|c| {
                let replicated = &replicated;
                parts(c)
                    .into_iter()
                    .filter(move |p| decls::part_replicates(c, p, replicated))
                    .map(|p| p.local_id)
            })
            .collect();
        let extends = if brushes.is_empty() {
            Vec::new()
        } else {
            vec![brushes::Extends {
                point: brushes::POINT.to_string(),
                version: brushes::EXTENDS_VERSION.to_string(),
                fuel: Some(brushes::FUEL),
            }]
        };
        // Each item's state, declared as the mod's item components, and its kind's
        // patch that carries them [items-1].
        let mut item_files = Vec::new();
        for c in input.components.iter().filter(|c| c.is_item()) {
            let version_of = |part: &Part| {
                (
                    u32::from((input.persist)(&part.local_id).max(1)),
                    input.drafts.contains(&part.local_id),
                )
            };
            item_files.push(item_kinds::component_file(
                input.key_ns,
                c,
                input.prelude,
                &self.resolved.asset_registries,
                &version_of,
            )?);
            item_files.push(item_kinds::kind_patch(input.key_ns, c));
        }
        Ok(Linked {
            replicated_parts,
            extends,
            player_frame,
            data_files: decls::amount_kind_files(
                input.key_ns,
                input.mod_id,
                &input
                    .amounts
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !input.amount_owners.iter().any(|(at, _)| at == i))
                    .map(|(_, a)| a.clone())
                    .collect::<Vec<_>>(),
            )
            .into_iter()
            .chain(data_kinds::file(
                input.prelude,
                data_kinds::Takes {
                    words: decls::data_words(&self.bundle),
                    scripts: self.resolved.script_calls,
                    server_keys: decls::data_server_keys(&self.bundle),
                },
            ))
            .chain(decls::block_component_files(
                input.key_ns,
                input.components,
                input.persist,
            ))
            .chain(item_files)
            .chain(self.catalog(input))
            .collect(),
            component,
            core: core.bytes,
            declarations,
            contract_toml,
            pir: m,
        })
    }
}

/// The resources client code reads through what the module has: the local player
/// for `me`, the camera for `camera` [P6; reach-1], the pointer for `pointer`.
fn client_resources(m: &patina_ir::Module, glue: &glue::Glue<'_>) -> Result<Vec<u64>, String> {
    let mut ids = Vec::new();
    if m.function(client::ME).is_some() {
        ids.push(glue.local_player()?);
    }
    if client::CAMERA_FNS.iter().any(|f| m.function(f).is_some()) {
        ids.push(glue.camera_view()?);
    }
    // This machine's input: whose body, the action catalog and the tick's states
    // [P1, D5; client-team].
    if m.function(client::INPUT_HANDLE).is_some() {
        let me = glue.local_player()?;
        if !ids.contains(&me) {
            ids.push(me);
        }
        ids.push(glue.client_resource("action_catalog")?);
        ids.push(glue.client_resource("action_states")?);
    }
    // The pointer for `pointer` [P6; tier 1].
    if client::POINTER_FNS.iter().any(|f| m.function(f).is_some()) {
        ids.push(glue.pointer_view()?);
    }
    // The cursor target for `crosshair` [reach].
    if client::CROSSHAIR_FNS
        .iter()
        .any(|f| m.function(f).is_some())
    {
        ids.push(glue.cursor_target_view()?);
    }
    // The device for `me.device`, `me.gamepad` and `on device_changed` [tier 1].
    if client::DEVICE_FNS
        .iter()
        .chain([&client::DEVICE_CHANGED])
        .any(|f| m.function(f).is_some())
    {
        ids.push(glue.input_device_view()?);
    }
    Ok(ids)
}

/// The input functions the module's calls make, each once: client code's `held`
/// and `value`, and what they and the press system call [P1, D5; client-team].
fn add_input_fns(m: &mut patina_ir::Module, glue: &glue::Glue<'_>) -> Result<(), String> {
    let called = |m: &patina_ir::Module, name: &str| {
        m.function(name).is_none() && m.functions.iter().any(|f| calls(&f.body, name))
    };
    if called(m, client::INPUT_HELD) {
        m.functions.push(glue.input_held_fn());
    }
    if called(m, client::INPUT_VALUE) {
        let f = glue.input_value_fn(m)?;
        m.functions.push(f);
    }
    if called(m, client::INPUT_STATE) {
        let f = glue.input_state_fn(m)?;
        m.functions.push(f);
    }
    if called(m, client::INPUT_HANDLE) {
        let f = glue.input_handle_fn(m)?;
        m.functions.push(f);
    }
    Ok(())
}

/// How text is made for each reader by mod `mod_id` ([`Backend::text_form`]), from
/// the host's bundle: `None` when it has no `LocArg` [C11; screens-text-1].
pub(crate) fn text_form_of(
    bundle: &HostBundle,
    plain_key: &str,
    mod_id: &str,
    action: Option<patina_sema::Ty>,
) -> Option<patina_ir::text::TextForm> {
    let case = |name: &str| -> Option<u8> {
        u8::try_from(bundle.schemas.variant("LocArg", name).ok()?.index).ok()
    };
    Some(patina_ir::text::TextForm {
        prefix: format!("{mod_id}.text"),
        plain: plain_key.to_string(),
        plain_arg: "text".into(),
        cases: patina_ir::text::ArgCases {
            string: case("Str")?,
            item: case("Item")?,
            int: case("Int")?,
            float: case("Float")?,
            text: case("Text")?,
            duration: case("DurationMs")?,
            timestamp: case("TimestampMs")?,
            action: case("Action")?,
        },
        action,
    })
}
