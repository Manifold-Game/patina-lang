//! The package the engine loads with `--dev-mod`: the component, its contract summary
//! (`contract.toml`), and the persist versions the compiler keeps. Files are written
//! atomically (a temporary file renamed into place, the summary before the component),
//! so the engine's code watch never reads half a build.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use patina_host::HostBundle;
use wasmparser::{
    ComponentAlias, ComponentExternalKind, ComponentOuterAliasKind, ComponentType,
    ComponentTypeRef, InstanceTypeDeclaration, Parser, Payload, TypeBounds,
};

/// The summary format the engine reads (`manifold_modloader::SUMMARY_FORMAT`).
pub const SUMMARY_FORMAT: u32 = 2;

struct Entry {
    interface: String,
    version: String,
    functions: Vec<String>,
    resources: Vec<String>,
}

/// The component's `manifold:*` instance imports, in order, read as the engine reads
/// them (`manifold_contract::component::imports`).
fn imports(component: &[u8]) -> Result<Vec<Entry>, String> {
    let mut types: Vec<Option<Vec<(String, ComponentTypeRef)>>> = Vec::new();
    let mut out = Vec::new();
    let mut depth = 0usize;
    for payload in Parser::new(0).parse_all(component) {
        match payload.map_err(|e| e.to_string())? {
            Payload::ModuleSection { .. } | Payload::ComponentSection { .. } => depth += 1,
            Payload::End(_) => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            Payload::ComponentTypeSection(reader) => {
                for ty in reader {
                    types.push(match ty.map_err(|e| e.to_string())? {
                        ComponentType::Instance(decls) => Some(
                            decls
                                .iter()
                                .filter_map(|d| match d {
                                    InstanceTypeDeclaration::Export { name, ty } => {
                                        Some((name.name.to_string(), *ty))
                                    }
                                    _ => None,
                                })
                                .collect(),
                        ),
                        _ => None,
                    });
                }
            }
            Payload::ComponentAliasSection(reader) => {
                for alias in reader {
                    match alias.map_err(|e| e.to_string())? {
                        ComponentAlias::InstanceExport {
                            kind: ComponentExternalKind::Type,
                            ..
                        }
                        | ComponentAlias::Outer {
                            kind: ComponentOuterAliasKind::Type,
                            ..
                        } => types.push(None),
                        _ => {}
                    }
                }
            }
            Payload::ComponentExportSection(reader) => {
                for export in reader {
                    if export.map_err(|e| e.to_string())?.kind == ComponentExternalKind::Type {
                        types.push(None);
                    }
                }
            }
            Payload::ComponentImportSection(reader) => {
                for import in reader {
                    let import = import.map_err(|e| e.to_string())?;
                    let name = import.name.name;
                    match import.ty {
                        ComponentTypeRef::Type(_) => types.push(None),
                        ComponentTypeRef::Instance(idx) if name.starts_with("manifold:") => {
                            let exports = types
                                .get(idx as usize)
                                .and_then(|t| t.clone())
                                .ok_or_else(|| format!("{name}: not an instance type"))?;
                            let (path, version) =
                                name.split_once('@').ok_or("an unversioned import")?;
                            let mut functions = Vec::new();
                            let mut resources = Vec::new();
                            for (export, ty) in exports {
                                match ty {
                                    ComponentTypeRef::Func(_) => functions.push(export),
                                    ComponentTypeRef::Type(TypeBounds::SubResource) => {
                                        resources.push(export)
                                    }
                                    _ => {}
                                }
                            }
                            out.push(Entry {
                                interface: path.to_string(),
                                version: version.to_string(),
                                functions,
                                resources,
                            });
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

/// The component's `manifold:*` exports, unversioned, in order.
fn exports(component: &[u8]) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    for payload in Parser::new(0).parse_all(component) {
        match payload.map_err(|e| e.to_string())? {
            Payload::ModuleSection { .. } | Payload::ComponentSection { .. } => depth += 1,
            Payload::End(_) => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            Payload::ComponentExportSection(reader) => {
                for export in reader {
                    let export = export.map_err(|e| e.to_string())?;
                    if let Some((iface, version)) = export.name.name.split_once('@')
                        && iface.starts_with("manifold:")
                    {
                        out.push((iface.to_string(), version.to_string()));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `contract.toml` for `component`: its imports with each function's signature hash
/// from the host's signature list, and its exports. The same summary `cargo mod
/// build` writes, without the build hashes, which no host compares for a directory.
pub fn contract_toml(bundle: &HostBundle, component: &[u8]) -> Result<String, String> {
    // Only instances a host must define: those with a function or a resource.
    let imports: Vec<Entry> = imports(component)?
        .into_iter()
        .filter(|e| !e.functions.is_empty() || !e.resources.is_empty())
        .collect();
    let exports = exports(component)?;
    let mut versions: Vec<String> = imports.iter().map(|e| e.version.clone()).collect();
    versions.extend(exports.iter().map(|(_, v)| v.clone()));
    versions.sort();
    let contract = versions
        .last()
        .cloned()
        .ok_or("the component touches no contract interface")?;
    let mut out = String::from("# Generated by patina build. Do not edit.\n");
    let _ = writeln!(out, "format = {SUMMARY_FORMAT}");
    let _ = writeln!(out, "contract = {}", quote(&contract));
    let list: Vec<String> = exports.iter().map(|(i, _)| quote(i)).collect();
    let _ = writeln!(out, "exports = [{}]", list.join(", "));
    let _ = writeln!(out, "preview = []");
    for e in &imports {
        let _ = writeln!(out, "\n[[imports]]");
        let _ = writeln!(out, "interface = {}", quote(&e.interface));
        let _ = writeln!(out, "version = {}", quote(&e.version));
        let res: Vec<String> = e.resources.iter().map(|r| quote(r)).collect();
        let _ = writeln!(out, "resources = [{}]", res.join(", "));
        for f in &e.functions {
            let sig = bundle
                .signatures
                .get(&format!("{}.{f}", e.interface))
                .ok_or_else(|| format!("the host's signature list has no {}.{f}", e.interface))?;
            let _ = writeln!(out, "\n[[imports.functions]]");
            let _ = writeln!(out, "name = {}", quote(f));
            let _ = writeln!(out, "sig = {}", quote(sig));
        }
    }
    Ok(out)
}

/// Write `bytes` to `path` through a temporary file in the same folder.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("patina-tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The persist versions of a mod's parts, kept in `.patina/shapes.txt` in the mod's
/// folder: one line per part and version, `part version shape`. A part whose saved
/// shape changes gets the next version (O5); the engine refuses a changed shape at an
/// unchanged version, so the compiler must never get this wrong.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShapeLedger {
    rows: BTreeMap<String, Vec<(u16, String)>>,
}

impl ShapeLedger {
    pub fn read(text: &str) -> Self {
        let mut rows: BTreeMap<String, Vec<(u16, String)>> = BTreeMap::new();
        for line in text.lines() {
            let mut it = line.splitn(3, ' ');
            if let (Some(part), Some(v), Some(shape)) = (it.next(), it.next(), it.next())
                && let Ok(v) = v.parse()
            {
                rows.entry(part.to_string())
                    .or_default()
                    .push((v, shape.to_string()));
            }
        }
        ShapeLedger { rows }
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        for (part, versions) in &self.rows {
            for (v, shape) in versions {
                let _ = writeln!(out, "{part} {v} {shape}");
            }
        }
        out
    }

    /// Every part the ledger knows.
    pub fn parts(&self) -> Vec<String> {
        self.rows.keys().cloned().collect()
    }

    /// Every version of `part` with its shape, oldest first.
    pub fn rows(&self, part: &str) -> Vec<(u16, String)> {
        self.rows.get(part).cloned().unwrap_or_default()
    }

    /// The persist version of `part` with `shape`, recording a new one if the shape
    /// changed.
    pub fn version(&mut self, part: &str, shape: &str) -> u16 {
        let versions = self.rows.entry(part.to_string()).or_default();
        match versions.last() {
            Some((v, s)) if s == shape => *v,
            Some((v, _)) => {
                let next = v + 1;
                versions.push((next, shape.to_string()));
                next
            }
            None => {
                versions.push((1, shape.to_string()));
                1
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_get_new_versions_only_when_they_change() {
        let mut l = ShapeLedger::default();
        assert_eq!(l.version("counter--public", "clicks:I64"), 1);
        assert_eq!(l.version("counter--public", "clicks:I64"), 1);
        assert_eq!(l.version("counter--public", "clicks:I64,best:I64"), 2);
        let back = ShapeLedger::read(&l.text());
        assert_eq!(back, l);
    }
}

/// `[permissions] uses` from a `mod.toml`'s text: the platform nodes the mod's own
/// operations use, which its declarations carry.
pub fn uses_of_mod_toml(text: &str) -> Vec<String> {
    let mut section = String::new();
    let mut out = Vec::new();
    let mut open = false;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if !open && line.starts_with('[') && !line.starts_with("[\"") {
            section = line.trim_matches(['[', ']']).trim().to_string();
            continue;
        }
        let list = if open {
            Some(line)
        } else if section == "permissions" {
            line.strip_prefix("uses")
                .map(str::trim_start)
                .and_then(|l| l.strip_prefix('='))
                .map(str::trim)
        } else {
            None
        };
        let Some(list) = list else { continue };
        open = !list.contains(']');
        for item in list.trim_matches(['[', ']']).split(',') {
            let item = item.trim().trim_matches('"');
            if !item.is_empty() {
                out.push(item.to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod uses_tests {
    #[test]
    fn uses_are_read_from_permissions() {
        let toml = "[package]\nid = \"m\"\n\n# what it does\n[permissions]\nuses = [\"gameplay.presentation\", \"entity.others\"]\n\n[runtime]\nmemory = \"scratch\"\n";
        assert_eq!(
            super::uses_of_mod_toml(toml),
            vec!["gameplay.presentation", "entity.others"]
        );
        let multi = "[permissions]\nuses = [\n    \"a.b\",\n    \"c.d\",\n]\n";
        assert_eq!(super::uses_of_mod_toml(multi), vec!["a.b", "c.d"]);
        assert!(super::uses_of_mod_toml("[package]\nid = \"m\"\n").is_empty());
    }
}
