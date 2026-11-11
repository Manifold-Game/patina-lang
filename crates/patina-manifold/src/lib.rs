//! The Manifold host backend (docs/compiler-architecture.md, "The Manifold backend").
//!
//! Everything Manifold-specific is here: the Patina surface of its host
//! ([`bindings`]), components as parts and the mod's declarations ([`decls`]), the
//! glue the engine calls and the lowering of host instructions ([`glue`]), payload
//! codecs from its schemas ([`codec`]), screen bindings checked against the scripts
//! ([`screens`]), and the package it loads ([`package`]). The rest of the compiler
//! knows only the host bundle's shape.

pub mod bindings;
pub mod codec;
pub mod decls;
pub mod glue;
pub mod package;
pub mod screens;

use patina_host::{HostBundle, Prelude};
use patina_ir::lower::Lowered;
use patina_ir::{Module, SourceFile, frame, runtime};
use patina_sema::ComponentSig;
use wit_parser::{Resolve, WorldId};

use crate::bindings::Resolved;
use crate::decls::{DeclInput, ResourceDecl, SystemDecl, parts, type_id};
use crate::glue::{Glue, SYSTEM_ENTITY, UseHandler};

/// The server-only resource the backend keeps its entity-event subscription in, until
/// the engine takes declared entity-event handlers (script-host-access §1.1).
pub const RUNTIME_RESOURCE: &str = "patina-runtime";

/// The producer named in the debug section.
pub const PRODUCER: &str = concat!("patina ", env!("CARGO_PKG_VERSION"));

/// Manifold's backend over one host bundle.
pub struct Backend {
    pub bundle: HostBundle,
    pub resolve: Resolve,
    pub world: WorldId,
    pub resolved: Resolved,
}

/// The world every Patina mod targets: every import a game module may use, and the
/// exports the engine calls.
fn guest_world(version: &str) -> String {
    format!(
        "package patina:guest;\n\nworld guest {{\n    include manifold:worlds/imports@{version};\n    export manifold:core/plugin-lifecycle@{version};\n    export manifold:ecs/plugin-systems@{version};\n}}\n"
    )
}

/// What a module is linked from.
pub struct LinkInput<'a> {
    pub mod_id: &'a str,
    pub files: Vec<SourceFile>,
    pub components: &'a [ComponentSig],
    /// Each handler's lowered function, by `(component index, handler index)`.
    pub handlers: Vec<(usize, usize, &'a Lowered)>,
    /// A part's persist version, by its local id.
    pub persist: &'a dyn Fn(&str) -> u16,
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

impl Backend {
    pub fn new(bundle: HostBundle) -> Result<Self, String> {
        let resolved = bindings::resolve(&bundle)?;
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
            resolved,
        })
    }

    pub fn prelude(&self) -> Prelude {
        bindings::prelude()
    }

    pub fn link(&self, input: &LinkInput<'_>) -> Result<Linked, String> {
        let mut m = Module::new();
        m.files = input.files.clone();
        m.functions.extend(runtime::functions());
        m.functions.push(codec::varint_read());
        m.functions.push(codec::varint_write());

        let glue = Glue::new(&self.bundle, &self.resolve, &self.resolved, input.mod_id);
        let mut uses = Vec::new();
        for (ci, hi, lowered) in &input.handlers {
            let label = m.add_lowered(lowered);
            let component = &input.components[*ci];
            let handler = &component.handlers[*hi];
            if handler.event == "use" {
                uses.push(UseHandler {
                    component,
                    handler,
                    parts: parts(component),
                    frame: frame::layout(component),
                    label,
                });
            }
        }
        // Part codecs for every component a handler touches.
        let mut coded = std::collections::BTreeSet::new();
        for h in &uses {
            for part in &h.parts {
                if part.vars.is_empty() || !coded.insert(part.key(input.mod_id)) {
                    continue;
                }
                m.functions.push(codec::part_decoder(
                    &glue::decode_name(input.mod_id, part),
                    h.component,
                    part,
                    &h.frame,
                ));
                m.functions.push(codec::part_encoder(
                    &glue::encode_name(input.mod_id, part),
                    h.component,
                    part,
                    &h.frame,
                ));
            }
        }
        glue.lower_host(&mut m)?;

        let mut systems = Vec::new();
        let mut system_fns = Vec::new();
        let runtime_key = format!("{}:{RUNTIME_RESOURCE}", input.mod_id);
        if !uses.is_empty() {
            for h in &uses {
                let d = glue.dispatch(&mut m, h)?;
                m.functions.push(d);
            }
            let fp = glue.find_player_fn(&mut m)?;
            m.functions.push(fp);
            let sys = glue.entity_system(&mut m, &uses)?;
            system_fns.push(sys.name.clone());
            m.functions.push(sys);
            let mut components: Vec<u64> = Vec::new();
            for h in &uses {
                for part in &h.parts {
                    let id = type_id(&part.key(input.mod_id));
                    if !components.contains(&id) {
                        components.push(id);
                    }
                }
            }
            systems.push(SystemDecl {
                name: SYSTEM_ENTITY.into(),
                read_set: vec![type_id(&runtime_key)],
                write_set: vec![type_id(&runtime_key)],
                components,
            });
        }
        let resources = vec![ResourceDecl {
            local_id: RUNTIME_RESOURCE.into(),
            // `{ entity_subscription: u32 }`: none yet.
            default: vec![0],
        }];
        let declarations = decls::encode(
            &self.bundle,
            &DeclInput {
                mod_id: input.mod_id,
                components: input.components,
                systems: &systems,
                resources: &resources,
                persist: input.persist,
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
