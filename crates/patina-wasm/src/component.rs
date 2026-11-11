//! Wrapping a core module into a component with `wit-component`, the same encoder the
//! engine's own tooling uses. The world says what the component imports and exports;
//! `wit-component` keeps only the imports the core module uses and embeds the core
//! module unchanged, so its function indices (which the debug section names) hold.

use wit_parser::{Resolve, WorldId};

/// The component for `core`, a guest of `world`.
pub fn componentize(core: &[u8], resolve: &Resolve, world: WorldId) -> Result<Vec<u8>, String> {
    let mut bytes = core.to_vec();
    wit_component::embed_component_metadata(
        &mut bytes,
        resolve,
        world,
        wit_component::StringEncoding::UTF8,
    )
    .map_err(|e| format!("embedding the component type: {e:#}"))?;
    wit_component::ComponentEncoder::default()
        .module(&bytes)
        .map_err(|e| format!("reading the core module: {e:#}"))?
        .validate(true)
        .encode()
        .map_err(|e| format!("encoding the component: {e:#}"))
}

/// The core modules inside a component, in order.
pub fn core_modules(component: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for payload in wasmparser::Parser::new(0).parse_all(component) {
        if let Ok(wasmparser::Payload::ModuleSection {
            unchecked_range, ..
        }) = payload
        {
            out.push(component[unchecked_range].to_vec());
        }
    }
    out
}
