//! What Manifold's package says beside the component the engine loads with
//! `--dev-mod`: the contract summary (`contract.toml`), each saved field's kind as the
//! shape ledger spells it ([`patina_backend::ledger`]), and the platform nodes a mod
//! holds without asking.

use std::fmt::Write as _;

use patina_host::{HostBundle, Value};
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

/// A field kind as the shape ledger spells it, from the declared kind itself
/// ([`crate::decls::part_schema`]): `I64`, `Option(Enum(a|b))`,
/// `Record(x:F64|y:F64)`, `AssetRef(manifold:item)`. No spaces and no `;`, so kinds
/// stand in one column, `;` between fields.
pub fn kind_text(kind: &Value) -> String {
    fn go(v: &Value, out: &mut String) {
        match v {
            Value::Variant(name, None) => out.push_str(name),
            Value::Variant(name, Some(payload)) => {
                out.push_str(name);
                out.push('(');
                go(payload, out);
                out.push(')');
            }
            Value::Str(s) => out.push_str(s),
            Value::List(items) => {
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push('|');
                    }
                    go(item, out);
                }
            }
            // A field of a record or of a case (`name:kind`), a case (`name`, with
            // its fields in brackets when it has some), or any other record.
            Value::Struct(fields) => match fields.as_slice() {
                [(n, Value::Str(name)), (k, kind)] if n == "name" && k == "kind" => {
                    out.push_str(name);
                    out.push(':');
                    go(kind, out);
                }
                [(n, Value::Str(name)), (f, Value::List(of))] if n == "name" && f == "fields" => {
                    out.push_str(name);
                    if !of.is_empty() {
                        out.push('(');
                        go(&Value::List(of.clone()), out);
                        out.push(')');
                    }
                }
                _ => {
                    out.push('{');
                    for (i, (name, value)) in fields.iter().enumerate() {
                        if i > 0 {
                            out.push('|');
                        }
                        out.push_str(name);
                        out.push('=');
                        go(value, out);
                    }
                    out.push('}');
                }
            },
            other => out.push_str(&format!("{other:?}")),
        }
    }
    let mut out = String::new();
    go(kind, &mut out);
    out.replace([' ', ';', '\n', '\t'], "_")
}

/// A part's declared kinds as one ledger column: each field's [`kind_text`], `;`
/// between them; `-` for a part with no fields
/// ([`patina_backend::ledger::kinds_column`]).
pub fn kinds_text(schema: &[(String, Value)]) -> String {
    let kinds: Vec<String> = schema.iter().map(|(_, kind)| kind_text(kind)).collect();
    patina_backend::ledger::kinds_column(&kinds)
}

/// Whether a part with these kinds was declared otherwise by the compiler that wrote
/// rows without kinds: it declared an optional plain enum (`Mode?`) as `I64`, where
/// this one declares `Option(Enum(a|b))`. Such a row is not adopted: the part's
/// schema is not the one its version was given for.
fn declared_otherwise_before(kinds: &str) -> bool {
    const OPTIONAL_ENUM: &str = "Option(Enum(";
    kinds.match_indices(OPTIONAL_ENUM).any(|(i, _)| {
        // A plain enum's cases have no fields: its list closes before any bracket
        // opens.
        let cases = &kinds[i + OPTIONAL_ENUM.len()..];
        cases.find(')') < cases.find('(').or(Some(usize::MAX))
    })
}

/// How the shape ledger reads a part's rows from before kinds were recorded: as the
/// part's release when its shape is the part's, unless the compiler that wrote them
/// declared the part otherwise. It did for an optional plain enum
/// ([`declared_otherwise_before`]), and for an optional of a niche in a part a screen
/// reads (`retagged`: a synced `Task?`, which travels as the engine's `Option` now,
/// and as its value then) [R9-4].
pub fn kindless(kinds: &str, retagged: bool) -> patina_backend::KindlessRow {
    if retagged || declared_otherwise_before(kinds) {
        patina_backend::KindlessRow::Refuse
    } else {
        patina_backend::KindlessRow::Adopt
    }
}

#[cfg(test)]
#[path = "../tests/src/package_test.rs"]
mod tests;

/// The script host's nodes, which every game module holds without listing them (the
/// engine's `SCRIPT_HOST_NODES`; script-host-access spec decision 13). Any other mod
/// lists them under `[permissions] uses`, and the server operator grants them.
pub const GAME_MODULE_HOLDS: [&str; 4] = [
    "world.manage",
    "world.set-time",
    "team.manage",
    "message.send",
];

/// The platform nodes a mod holds without listing them under `[permissions] uses`, by
/// its `mod.toml`'s `[package] kind`: a game module's [`GAME_MODULE_HOLDS`] (a mod
/// naming no kind is one, as the engine reads it), and none for any other kind.
pub fn held_without_asking(text: &str) -> &'static [&'static str] {
    let mut section = "";
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            section = line;
            continue;
        }
        if section.replace(' ', "") == "[package]"
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "kind"
        {
            return if value.trim().trim_matches('"') == "game-module" {
                &GAME_MODULE_HOLDS
            } else {
                &[]
            };
        }
    }
    &GAME_MODULE_HOLDS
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
#[path = "../tests/src/package_uses_test.rs"]
mod uses_tests;

/// What a `mod.toml` declares of its own permissions [TIER-2 A2].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Declared {
    /// `[[permissions.declare]]`: each node, and whether only admins hold it
    /// without configuration (`default = "admin"`).
    pub nodes: Vec<(String, bool)>,
    /// `[[limits]]`.
    pub limits: Vec<LimitOf>,
}

/// One `[[limits]]` entry: its defaults for a player and an admin, and its ceiling.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LimitOf {
    pub name: String,
    pub player: i64,
    pub admin: i64,
    pub max: i64,
}

/// A whole number as TOML writes one (`1_048_576`, `-3`); none for anything else.
fn toml_int(text: &str) -> Option<i64> {
    text.trim().replace('_', "").parse().ok()
}

/// `[[permissions.declare]]` and `[[limits]]` from a `mod.toml`'s text, in order:
/// `name`, `default = "player" | "admin"`, and a limit's `default = { player = …,
/// admin = … }` and `max`, each on a line of its own, as the engine's docs write
/// them. The engine checks them again when it loads the mod.
pub fn declared_of_mod_toml(text: &str) -> Declared {
    #[derive(PartialEq)]
    enum In {
        Other,
        Node,
        Limit,
    }
    let mut at = In::Other;
    let mut out = Declared::default();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            at = match line.replace(' ', "").as_str() {
                "[[permissions.declare]]" => {
                    out.nodes.push((String::new(), false));
                    In::Node
                }
                "[[limits]]" => {
                    out.limits.push(LimitOf::default());
                    In::Limit
                }
                _ => In::Other,
            };
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        let text_value = value.trim_matches('"').to_string();
        match at {
            In::Node => {
                let node = out.nodes.last_mut().expect("an entry");
                match key {
                    "name" => node.0 = text_value,
                    "default" => node.1 = text_value == "admin",
                    _ => {}
                }
            }
            In::Limit => {
                let limit = out.limits.last_mut().expect("an entry");
                match key {
                    "name" => limit.name = text_value,
                    "max" => limit.max = toml_int(value).unwrap_or(0),
                    "default" => {
                        for part in value.trim_matches(['{', '}']).split(',') {
                            if let Some((k, v)) = part.split_once('=') {
                                let v = toml_int(v).unwrap_or(0);
                                match k.trim() {
                                    "player" => limit.player = v,
                                    "admin" => limit.admin = v,
                                    _ => {}
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            In::Other => {}
        }
    }
    out
}
