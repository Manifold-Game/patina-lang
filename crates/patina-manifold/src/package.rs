//! The package the engine loads with `--dev-mod`: the component, its contract summary
//! (`contract.toml`), and the persist versions the compiler keeps. Files are written
//! atomically (a temporary file renamed into place, the summary before the component),
//! so the engine's code watch never reads half a build.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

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

/// The temporary file `path` is written through: beside it, and this process's own,
/// so a `watch` and a `build` of one folder at once never share one.
pub fn temp_path(path: &Path) -> std::path::PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!("{name}.{}.patina-tmp", std::process::id()))
}

/// Write `bytes` to `path` through a temporary file in the same folder, renamed
/// into place. When either step fails the temporary file is removed and `path` is
/// as it was.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = temp_path(path);
    let done = std::fs::write(&tmp, bytes)
        .map_err(|e| format!("{}: {e}", tmp.display()))
        .and_then(|()| std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display())));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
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
/// between them; `-` for a part with no fields.
pub fn kinds_text(schema: &[(String, Value)]) -> String {
    if schema.is_empty() {
        return "-".into();
    }
    schema
        .iter()
        .map(|(_, kind)| kind_text(kind))
        .collect::<Vec<_>>()
        .join(";")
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

/// One row of the shape ledger: a version of a part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub version: u16,
    /// The fields by name and type as written: `clicks:int,phase:Phase`.
    pub shape: String,
    /// The fields' declared kinds ([`kinds_text`]); `None` for a row written before
    /// kinds were recorded.
    pub kinds: Option<String>,
}

/// The persist versions of a mod's parts, kept in `.patina/shapes.txt` in the mod's
/// folder: one line per part and version, `part version shape kinds`. A part whose
/// saved shape changes gets the next version (O5); the engine refuses a changed shape
/// at an unchanged version, so the compiler must never get this wrong.
///
/// `shape` is the fields by name and type, as written (`phase:Phase,time_left:time`);
/// `kinds` is what the engine is told each field is
/// (`Enum(waiting|countdown|playing|results);F64`), so adding a case to an enum or a
/// field to a struct is a change though no name is. The version rises when either
/// column changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShapeLedger {
    rows: BTreeMap<String, Vec<Row>>,
}

impl ShapeLedger {
    pub fn read(text: &str) -> Self {
        let mut rows: BTreeMap<String, Vec<Row>> = BTreeMap::new();
        for line in text.lines() {
            let mut it = line.split(' ');
            if let (Some(part), Some(v)) = (it.next(), it.next())
                && let Ok(version) = v.parse()
            {
                rows.entry(part.to_string()).or_default().push(Row {
                    version,
                    shape: it.next().unwrap_or("").to_string(),
                    kinds: it.next().map(str::to_string),
                });
            }
        }
        ShapeLedger { rows }
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        for (part, versions) in &self.rows {
            for row in versions {
                let _ = write!(out, "{part} {} {}", row.version, row.shape);
                if let Some(kinds) = &row.kinds {
                    let _ = write!(out, " {kinds}");
                }
                out.push('\n');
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
        self.rows
            .get(part)
            .map(|rows| rows.iter().map(|r| (r.version, r.shape.clone())).collect())
            .unwrap_or_default()
    }

    /// The newest row of `part`.
    pub fn newest(&self, part: &str) -> Option<&Row> {
        self.rows.get(part)?.last()
    }

    /// The persist version of `part` with `shape` and `kinds`, recording a new one
    /// if either changed. A row from before kinds were recorded takes these kinds
    /// and keeps its version when its shape is the same, unless the compiler that
    /// wrote it declared this part otherwise ([`declared_otherwise_before`]).
    pub fn version(&mut self, part: &str, shape: &str, kinds: &str) -> u16 {
        let versions = self.rows.entry(part.to_string()).or_default();
        let next = match versions.last_mut() {
            Some(row) if row.shape == shape => match &row.kinds {
                Some(k) if k == kinds => return row.version,
                None if !declared_otherwise_before(kinds) => {
                    row.kinds = Some(kinds.to_string());
                    return row.version;
                }
                _ => row.version + 1,
            },
            Some(row) => row.version + 1,
            None => 1,
        };
        versions.push(Row {
            version: next,
            shape: shape.to_string(),
            kinds: Some(kinds.to_string()),
        });
        next
    }
}

#[cfg(test)]
mod write_tests {
    use super::*;

    #[test]
    fn a_write_that_fails_leaves_no_temporary_file_and_the_target_as_it_was() {
        let dir = std::env::temp_dir().join(format!("patina-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.component.wasm");
        write_atomic(&file, b"one").unwrap();
        write_atomic(&file, b"two").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        // A folder stands where the file should go: the rename fails.
        let taken = dir.join("b.component.wasm");
        std::fs::create_dir_all(taken.join("inside")).unwrap();
        let e = write_atomic(&taken, b"three").unwrap_err();
        assert!(e.contains("b.component.wasm"), "{e}");
        let left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(left.iter().all(|n| !n.ends_with(".patina-tmp")), "{left:?}");
        assert!(taken.join("inside").is_dir());
        // The temporary file is this process's own, and still ends as mods ignore it.
        let tmp = temp_path(&file);
        let name = tmp.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(
            name,
            format!("a.component.wasm.{}.patina-tmp", std::process::id())
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_get_new_versions_only_when_they_change() {
        let mut l = ShapeLedger::default();
        assert_eq!(l.version("counter--public", "clicks:int", "I64"), 1);
        assert_eq!(l.version("counter--public", "clicks:int", "I64"), 1);
        assert_eq!(
            l.version("counter--public", "clicks:int,best:int", "I64;I64"),
            2
        );
        let back = ShapeLedger::read(&l.text());
        assert_eq!(back, l);
    }

    #[test]
    fn kinds_alone_raise_a_version() {
        let mut l = ShapeLedger::default();
        assert_eq!(l.version("k--public", "phase:Phase", "Enum(a|b)"), 1);
        assert_eq!(l.version("k--public", "phase:Phase", "Enum(a|b|c)"), 2);
        assert_eq!(l.version("k--public", "phase:Phase", "Enum(a|b|c)"), 2);
        assert_eq!(
            l.text(),
            "k--public 1 phase:Phase Enum(a|b)\nk--public 2 phase:Phase Enum(a|b|c)\n"
        );
    }

    #[test]
    fn a_row_without_kinds_is_adopted_once() {
        let mut l = ShapeLedger::read("counter 1 \ncounter--public 3 clicks:int\n");
        assert_eq!(l.version("counter", "", "-"), 1);
        assert_eq!(l.version("counter--public", "clicks:int", "I64"), 3);
        assert_eq!(l.text(), "counter 1  -\ncounter--public 3 clicks:int I64\n");
        assert_eq!(ShapeLedger::read(&l.text()), l);
        // An optional plain enum was a number to the compiler that wrote such a row.
        let mut l = ShapeLedger::read("c--public 1 mode:Mode?\n");
        assert_eq!(l.version("c--public", "mode:Mode?", "Option(Enum(a|b))"), 2);
        // An optional enum with values was declared as it is now.
        let mut l = ShapeLedger::read("c--public 1 stop:Stop?\n");
        let kinds = "Option(Enum(never|after(t:F64)))";
        assert_eq!(l.version("c--public", "stop:Stop?", kinds), 1);
    }

    #[test]
    fn kinds_are_spelled_from_the_declared_value() {
        let case = |name: &str, fields: Vec<Value>| {
            Value::record([("name", Value::str(name)), ("fields", Value::List(fields))])
        };
        let field =
            |name: &str, kind: Value| Value::record([("name", Value::str(name)), ("kind", kind)]);
        let plain = Value::variant(
            "Enum",
            Value::List(vec![case("a", vec![]), case("b", vec![])]),
        );
        assert_eq!(kind_text(&plain), "Enum(a|b)");
        let record = Value::variant(
            "Record",
            Value::List(vec![
                field("x", Value::unit("I64")),
                field("y", Value::unit("F64")),
            ]),
        );
        assert_eq!(
            kind_text(&Value::variant("Option", record.clone())),
            "Option(Record(x:I64|y:F64))"
        );
        let with_values = Value::variant(
            "Enum",
            Value::List(vec![
                case("never", vec![]),
                case("after", vec![field("t", Value::unit("F64"))]),
            ]),
        );
        assert_eq!(kind_text(&with_values), "Enum(never|after(t:F64))");
        assert_eq!(
            kind_text(&Value::variant("AssetRef", Value::str("manifold:item"))),
            "AssetRef(manifold:item)"
        );
        let schema = vec![
            ("n".to_string(), Value::unit("I64")),
            ("p".to_string(), record),
        ];
        assert_eq!(kinds_text(&schema), "I64;Record(x:I64|y:F64)");
        assert_eq!(kinds_text(&[]), "-");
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
