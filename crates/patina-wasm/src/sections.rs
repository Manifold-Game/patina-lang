//! Custom sections of a component: a host's or the compiler's own records riding in
//! the bytes it loads (the reload shape, a mod's `pub` surface). A custom section
//! means nothing to a runtime that does not look for it.

use wasmparser::{Parser, Payload};

fn leb128(mut n: u32, out: &mut Vec<u8>) {
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// `component` with a custom section `name` holding `data` after its last section.
/// A custom section means nothing to a host that does not look for it: the
/// component validates and loads as before.
pub fn with_custom_section(mut component: Vec<u8>, name: &str, data: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(name.len() + data.len() + 5);
    leb128(name.len() as u32, &mut body);
    body.extend_from_slice(name.as_bytes());
    body.extend_from_slice(data);
    component.push(0);
    leb128(body.len() as u32, &mut component);
    component.extend_from_slice(&body);
    component
}

/// The data of the component's own custom section `name` (the last, if it has
/// several); `None` when it has none or is no component.
pub fn custom_section(component: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut found = None;
    let mut depth = 0usize;
    for payload in Parser::new(0).parse_all(component) {
        match payload.ok()? {
            Payload::ModuleSection { .. } | Payload::ComponentSection { .. } => depth += 1,
            Payload::End(_) => depth = depth.saturating_sub(1),
            Payload::CustomSection(section) if depth == 0 && section.name() == name => {
                found = Some(section.data().to_vec());
            }
            _ => {}
        }
    }
    found
}

/// The data of custom section `name` of the core module `bytes` holds, whether
/// `bytes` is that module or a component that embeds it: the first such section, at
/// any depth. A component keeps its core module's own sections (the debug section a
/// module's backend wrote) inside the module; a host reads them here.
pub fn module_custom_section(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    for payload in Parser::new(0).parse_all(bytes) {
        if let Payload::CustomSection(section) = payload.ok()?
            && section.name() == name
        {
            return Some(section.data().to_vec());
        }
    }
    None
}

#[cfg(test)]
#[path = "../tests/src/sections_test.rs"]
mod tests;
