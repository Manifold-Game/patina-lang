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
pub mod codec;
pub mod decls;
pub mod glue;
pub mod package;
pub mod screens;

use patina_host::HostBundle;
use patina_ir::lower::Lowered;
use patina_ir::{Module, SourceFile, frame, runtime};
use patina_sema::{ComponentSig, HostPrelude, Ty};
use wit_parser::{Resolve, WorldId};

use crate::bindings::Resolved;
use crate::decls::{DeclInput, HandlerDecl, SystemDecl, parts, type_id};
use crate::glue::{Frame, Glue, SYSTEM_ENTITY, UseDispatch};

/// The producer named in the debug section.
pub const PRODUCER: &str = concat!("patina ", env!("CARGO_PKG_VERSION"));

/// Manifold's backend over one host bundle.
pub struct Backend {
    pub bundle: HostBundle,
    pub resolve: Resolve,
    pub world: WorldId,
    pub prelude: HostPrelude,
    pub resolved: Resolved,
}

/// The world every Patina mod targets: every import a game module may use, and the
/// exports the engine calls.
fn guest_world(version: &str) -> String {
    format!(
        "package patina:guest;\n\nworld guest {{\n    include manifold:worlds/imports@{version};\n    export manifold:core/plugin-lifecycle@{version};\n    export manifold:ecs/plugin-systems@{version};\n}}\n"
    )
}

/// Which body of a component.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BodyRef {
    Handler(usize),
    Fn(usize),
}

/// What a module is linked from.
pub struct LinkInput<'a> {
    pub mod_id: &'a str,
    pub files: Vec<SourceFile>,
    pub components: &'a [ComponentSig],
    /// Each body's lowered function, by component index and which body.
    pub bodies: Vec<(usize, BodyRef, &'a Lowered)>,
    /// A part's persist version, by its local id.
    pub persist: &'a dyn Fn(&str) -> u16,
    /// The platform nodes the mod's own operations use (`mod.toml`'s `[permissions]
    /// uses`): the host scopes a mod's `mod-self` operations by these.
    pub uses: &'a [String],
}

/// A linked module: the component and what goes with it.
pub struct Linked {
    pub component: Vec<u8>,
    pub core: Vec<u8>,
    pub declarations: Vec<u8>,
    pub contract_toml: String,
    /// The module as PIR, after host lowering (for `--emit pir` and tests).
    pub pir: Module,
}

/// The components a run on component `c` reaches: itself, then what it needs, and
/// what those need.
fn reach(components: &[ComponentSig], c: usize) -> Vec<usize> {
    let mut out = vec![c];
    let mut k = 0;
    while k < out.len() {
        for n in &components[out[k]].needs {
            if let Some(i) = components.iter().position(|x| x.name == n.component)
                && !out.contains(&i)
            {
                out.push(i);
            }
        }
        k += 1;
    }
    out
}

impl Backend {
    pub fn new(bundle: HostBundle) -> Result<Self, String> {
        let prelude = bindings::prelude();
        let resolved = bindings::resolve(&bundle, &prelude)?;
        let mut resolve = bundle.wit.resolve()?;
        let pkg = resolve
            .push_source("patina-guest.wit", &guest_world(&resolved.version))
            .map_err(|e| format!("the guest world: {e:#}"))?;
        let world = resolve
            .select_world(&[pkg], Some("guest"))
            .map_err(|e| format!("the guest world: {e:#}"))?;
        Ok(Backend {
            bundle,
            resolve,
            world,
            prelude,
            resolved,
        })
    }

    /// What the checker sees: the host prelude.
    pub fn prelude(&self) -> HostPrelude {
        self.prelude.clone()
    }

    pub fn link(&self, input: &LinkInput<'_>) -> Result<Linked, String> {
        let mut m = Module::new();
        m.files = input.files.clone();
        m.functions.extend(runtime::functions());
        m.functions.push(codec::varint_read());
        m.functions.push(codec::varint_write());

        let glue = Glue::new(&self.bundle, &self.resolve, &self.resolved, input.mod_id);
        let frames: Vec<Frame<'_>> = input
            .components
            .iter()
            .map(|c| Frame {
                component: c,
                parts: parts(c),
                layout: frame::layout(c),
            })
            .collect();
        let mut labels = std::collections::BTreeMap::new();
        for (ci, body, lowered) in &input.bodies {
            let label = m.add_lowered(lowered);
            labels.insert((*ci, *body), label);
        }
        // Each component's `use` handlers: the one for players and the one for anything.
        let mut dispatches = Vec::new();
        for (ci, c) in input.components.iter().enumerate() {
            let mut d = UseDispatch {
                component: ci,
                player: None,
                other: None,
                reach: reach(input.components, ci),
            };
            for (hi, h) in c.handlers.iter().enumerate() {
                if h.event_id != self.resolved.use_event {
                    continue;
                }
                let Some(label) = labels.get(&(ci, BodyRef::Handler(hi))) else {
                    continue;
                };
                if h.filter() == Some(Ty::Player) {
                    d.player = Some((h, *label));
                } else {
                    d.other = Some((h, *label));
                }
            }
            if d.player.is_some() || d.other.is_some() {
                dispatches.push(d);
            }
        }
        // Part codecs for every component a dispatch reaches.
        let mut coded = std::collections::BTreeSet::new();
        for d in &dispatches {
            for &c in &d.reach {
                let fr = &frames[c];
                for part in &fr.parts {
                    if part.vars.is_empty() || !coded.insert(part.key(input.mod_id)) {
                        continue;
                    }
                    m.functions.push(codec::part_decoder(
                        &glue::decode_name(input.mod_id, part),
                        fr.component,
                        part,
                        &fr.layout,
                    ));
                    if !part.settings {
                        m.functions.push(codec::part_encoder(
                            &glue::encode_name(input.mod_id, part),
                            fr.component,
                            part,
                            &fr.layout,
                        ));
                    }
                }
            }
        }
        glue.lower_host(&mut m)?;

        let mut systems = Vec::new();
        let mut handlers = Vec::new();
        let mut system_fns = Vec::new();
        if !dispatches.is_empty() {
            for d in &dispatches {
                let f = glue.dispatch(&mut m, d, &frames)?;
                m.functions.push(f);
            }
            let fp = glue.find_player_fn(&mut m)?;
            m.functions.push(fp);
            let sys = glue.entity_system(&mut m, &dispatches, &frames)?;
            system_fns.push(sys.name.clone());
            m.functions.push(sys);
            let mut components: Vec<u64> = Vec::new();
            let mut writes: Vec<u64> = Vec::new();
            for d in &dispatches {
                for &c in &d.reach {
                    for part in &frames[c].parts {
                        let id = type_id(&part.key(input.mod_id));
                        if !components.contains(&id) {
                            components.push(id);
                        }
                        if !part.settings && !writes.contains(&id) {
                            writes.push(id);
                        }
                    }
                }
            }
            systems.push(SystemDecl {
                name: SYSTEM_ENTITY.into(),
                read_set: vec![],
                write_set: vec![],
                components,
                writes,
            });
            // The engine fills the system's inbox with the entity events it handles.
            handlers.push(HandlerDecl {
                system: SYSTEM_ENTITY.into(),
                entity_kinds: 1 << self.resolved.interacted_bit,
            });
        }
        let declarations = decls::encode(
            &self.bundle,
            &DeclInput {
                mod_id: input.mod_id,
                components: input.components,
                prelude: &self.prelude,
                systems: &systems,
                handlers: &handlers,
                persist: input.persist,
                uses: input.uses,
            },
        )?;
        let names: Vec<&str> = system_fns.iter().map(String::as_str).collect();
        glue.exports(&mut m, declarations.clone(), &names)?;

        let core = patina_wasm::assemble(&m, PRODUCER)?;
        let component =
            patina_wasm::component::componentize(&core.bytes, &self.resolve, self.world)?;
        let contract_toml = package::contract_toml(&self.bundle, &component)?;
        Ok(Linked {
            component,
            core: core.bytes,
            declarations,
            contract_toml,
            pir: m,
        })
    }
}
