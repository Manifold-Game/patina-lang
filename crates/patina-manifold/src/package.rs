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

/// The persist versions of a mod's releases, kept in `.patina/shapes.txt` in the mod's
/// folder: one line per part and released version, `part version shape kinds`. A
/// release whose part's saved shape changed records the next version (O5), and
/// `patina publish` is what records it (D09). A build only reads the ledger: a part
/// whose shape no release has had is a draft of the next version, the same draft
/// however often a session's saves move its shape, and the engine carries a draft's
/// saved copies over by name. The engine refuses a changed shape at an unchanged
/// released version, so the compiler must never get this wrong.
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

/// Why a ledger's text is not a ledger: the line (from 1) and what is wrong with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for LedgerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.line, self.message)
    }
}

/// What the ledger file says of itself, above its rows.
pub const LEDGER_HEADER: &str = "# Patina's persist versions for this mod's releases, one line per part and released version: part version shape kinds.\n# `patina publish` adds the rows; a build only reads them. Commit this file with the scripts. Do not edit or delete it: saved worlds are read by these versions.\n";

/// A part's persist version as a build declares it (D09): one a release recorded,
/// or a draft of the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Persist {
    pub version: u16,
    /// No release has had this shape: a development build declares the version a
    /// draft, and `patina publish` records it.
    pub draft: bool,
}

impl ShapeLedger {
    /// Read a ledger's text. Anything that is not a row, a comment (`#`) or a blank
    /// line is an error, and so is a version of a part recorded twice with two
    /// shapes, or after a higher one: the ledger is the only record of a mod's
    /// persist versions, so one that cannot be read whole is not guessed at (a file
    /// left with merge markers would otherwise lose rows silently).
    pub fn parse(text: &str) -> Result<Self, LedgerError> {
        let mut rows: BTreeMap<String, Vec<Row>> = BTreeMap::new();
        // Where each row was read, for messages.
        let mut at: BTreeMap<(String, u16), usize> = BTreeMap::new();
        for (i, line) in text.lines().enumerate() {
            let number = i + 1;
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let not_a_row = || LedgerError {
                line: number,
                message: format!(
                    "`{line}` is not a row of the shape ledger (`part version shape kinds`): the file holds this mod's persist versions, so fix it by hand or restore it"
                ),
            };
            let fields: Vec<&str> = line.split(' ').collect();
            let (part, version) = match fields.as_slice() {
                [part, version, ..] if fields.len() <= 4 => (*part, *version),
                _ => return Err(not_a_row()),
            };
            let named = !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            let version: u16 = match version.parse() {
                Ok(v) if v >= 1 && named => v,
                _ => return Err(not_a_row()),
            };
            let row = Row {
                version,
                shape: fields.get(2).copied().unwrap_or("").to_string(),
                kinds: fields.get(3).map(|k| k.to_string()),
            };
            let versions = rows.entry(part.to_string()).or_default();
            if let Some(same) = versions.iter_mut().find(|r| r.version == version) {
                // The same row twice (both sides of a merge) is one row; one of the
                // two may be from before kinds were recorded.
                let agree = same.shape == row.shape
                    && (same.kinds == row.kinds || same.kinds.is_none() || row.kinds.is_none());
                if !agree {
                    let first = at[&(part.to_string(), version)];
                    let spell = |r: &Row| match &r.kinds {
                        Some(k) if r.shape == same_shape(&row, same) => {
                            format!("{} {k}", r.shape)
                        }
                        _ => r.shape.clone(),
                    };
                    return Err(LedgerError {
                        line: number,
                        message: format!(
                            "version {version} of `{part}` is recorded twice, as `{}` (line {first}) and as `{}`: two saved shapes cannot share a version, so give one of them the next version by hand",
                            spell(same),
                            spell(&row)
                        ),
                    });
                }
                if same.kinds.is_none() {
                    same.kinds = row.kinds;
                }
                continue;
            }
            if let Some(last) = versions.last()
                && last.version > version
            {
                return Err(LedgerError {
                    line: number,
                    message: format!(
                        "version {version} of `{part}` comes after version {} (line {}): a part's rows go from its oldest version to its newest",
                        last.version,
                        at[&(part.to_string(), last.version)]
                    ),
                });
            }
            at.insert((part.to_string(), version), number);
            versions.push(row);
        }
        Ok(ShapeLedger { rows })
    }

    /// The ledger as its file holds it: [`LEDGER_HEADER`], then the rows.
    pub fn text(&self) -> String {
        let mut out = String::from(LEDGER_HEADER);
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

    /// The declared kinds of `part` at `version` ([`kinds_text`]), when its row has
    /// them [O5; versioning-2].
    pub fn kinds_of(&self, part: &str, version: u16) -> Option<&str> {
        self.rows
            .get(part)?
            .iter()
            .find(|r| r.version == version)?
            .kinds
            .as_deref()
    }

    /// The newest row of `part`: the one with its highest version.
    pub fn newest(&self, part: &str) -> Option<&Row> {
        self.rows.get(part)?.last()
    }

    /// The persist version a build declares for `part` with `shape` and `kinds`
    /// (D09): the released one when the part's newest row is this shape, else a
    /// draft one past the part's highest, whatever versions were skipped. Only a
    /// lookup: the ledger is not changed, so every save of a session gives a part
    /// whose shape moves the same draft. A row from before kinds were recorded is
    /// this shape when its fields are, unless the compiler that wrote it declared
    /// this part otherwise ([`declared_otherwise_before`]).
    ///
    /// An error when the part has had every version there is.
    pub fn version(&self, part: &str, shape: &str, kinds: &str) -> Result<Persist, String> {
        // Rows are kept in rising order ([`ShapeLedger::parse`] refuses any other).
        let newest = self.newest(part);
        if let Some(row) = newest
            && released_as(row, shape, kinds)
        {
            return Ok(Persist {
                version: row.version,
                draft: false,
            });
        }
        let highest = newest.map_or(0, |r| r.version);
        let next = highest.checked_add(1).ok_or_else(|| {
            format!("`{part}` has had {highest} saved shapes, the most a part can have")
        })?;
        Ok(Persist {
            version: next,
            draft: true,
        })
    }

    /// Give the newest row of `part`, when it is `version` and was written before
    /// kinds were recorded, these `kinds` (a session's own reading of it, D09: a
    /// build doesn't write the ledger).
    pub fn adopt_kinds(&mut self, part: &str, version: u16, kinds: &str) {
        if let Some(row) = self.rows.get_mut(part).and_then(|r| r.last_mut())
            && row.version == version
            && row.kinds.is_none()
        {
            row.kinds = Some(kinds.to_string());
        }
    }

    /// Record a release of `part` with `shape` and `kinds` (`patina publish`, D09):
    /// a draft becomes the part's next row, and a row from before kinds were
    /// recorded takes these kinds. The version [`ShapeLedger::version`] gives.
    pub fn record(&mut self, part: &str, shape: &str, kinds: &str) -> Result<u16, String> {
        let persist = self.version(part, shape, kinds)?;
        let versions = self.rows.entry(part.to_string()).or_default();
        if persist.draft {
            versions.push(Row {
                version: persist.version,
                shape: shape.to_string(),
                kinds: Some(kinds.to_string()),
            });
        } else if let Some(row) = versions.last_mut()
            && row.kinds.is_none()
        {
            row.kinds = Some(kinds.to_string());
        }
        Ok(persist.version)
    }
}

/// Whether `row` is the release of a part with `shape` and `kinds`.
fn released_as(row: &Row, shape: &str, kinds: &str) -> bool {
    row.shape == shape
        && match &row.kinds {
            Some(k) => k == kinds,
            None => !declared_otherwise_before(kinds),
        }
}

/// The shape two rows of one version share, if they do (for a message that shows
/// their kinds only when the shapes cannot tell them apart).
fn same_shape<'r>(a: &'r Row, b: &Row) -> &'r str {
    if a.shape == b.shape { &a.shape } else { "" }
}

#[cfg(test)]
mod section_tests {
    use super::*;

    #[test]
    fn a_custom_section_is_read_back_and_only_from_the_component_itself() {
        // An empty component: the magic number, version 13, layer 1.
        let empty = vec![0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00];
        assert_eq!(custom_section(&empty, "patina:x"), None);
        let long = "y".repeat(300);
        let one = with_custom_section(empty.clone(), "patina:x", long.as_bytes());
        assert_eq!(custom_section(&one, "patina:x"), Some(long.into_bytes()));
        assert_eq!(custom_section(&one, "patina:other"), None);
        // Written again, the newer one is the one read.
        let two = with_custom_section(one, "patina:x", b"new");
        assert_eq!(custom_section(&two, "patina:x"), Some(b"new".to_vec()));
        wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
            .validate_all(&two)
            .expect("still a component");
        assert_eq!(custom_section(b"not wasm", "patina:x"), None);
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

    fn rows(l: &ShapeLedger) -> String {
        l.text()[LEDGER_HEADER.len()..].to_string()
    }

    fn parsed(text: &str) -> ShapeLedger {
        ShapeLedger::parse(text).unwrap()
    }

    #[test]
    fn shapes_get_new_versions_only_when_they_change() {
        let mut l = ShapeLedger::default();
        assert_eq!(l.record("counter--public", "clicks:int", "I64"), Ok(1));
        assert_eq!(l.record("counter--public", "clicks:int", "I64"), Ok(1));
        assert_eq!(
            l.record("counter--public", "clicks:int,best:int", "I64;I64"),
            Ok(2)
        );
        assert_eq!(parsed(&l.text()), l);
    }

    /// D09: a build looks its versions up. A shape no release had is a draft one
    /// past the newest row, the same draft however the shape moves again, and the
    /// ledger is not changed; a publish records it.
    #[test]
    fn a_changed_shape_is_a_draft_of_the_next_version_and_the_ledger_is_unchanged() {
        let l = parsed("c--public 1 a:int I64\n");
        let before = l.text();
        let released = Persist {
            version: 1,
            draft: false,
        };
        let draft = Persist {
            version: 2,
            draft: true,
        };
        assert_eq!(l.version("c--public", "a:int", "I64"), Ok(released));
        assert_eq!(l.version("c--public", "a:int,b:int", "I64;I64"), Ok(draft));
        assert_eq!(
            l.version("c--public", "a:int,b:float", "I64;F64"),
            Ok(draft)
        );
        // Back to the release's shape: the release.
        assert_eq!(l.version("c--public", "a:int", "I64"), Ok(released));
        assert_eq!(l.text(), before);
        // A part no release had starts at a draft of 1.
        let first = Persist {
            version: 1,
            draft: true,
        };
        assert_eq!(l.version("d--public", "x:int", "I64"), Ok(first));
        // A publish records the draft, and the shape is that release from then on.
        let mut l = l;
        assert_eq!(l.record("c--public", "a:int,b:float", "I64;F64"), Ok(2));
        assert_eq!(
            l.version("c--public", "a:int,b:float", "I64;F64"),
            Ok(Persist {
                version: 2,
                draft: false
            })
        );
        assert_eq!(
            rows(&l),
            "c--public 1 a:int I64\nc--public 2 a:int,b:float I64;F64\n"
        );
    }

    #[test]
    fn kinds_alone_raise_a_version() {
        let mut l = ShapeLedger::default();
        assert_eq!(l.record("k--public", "phase:Phase", "Enum(a|b)"), Ok(1));
        assert_eq!(l.record("k--public", "phase:Phase", "Enum(a|b|c)"), Ok(2));
        assert_eq!(l.record("k--public", "phase:Phase", "Enum(a|b|c)"), Ok(2));
        assert_eq!(
            rows(&l),
            "k--public 1 phase:Phase Enum(a|b)\nk--public 2 phase:Phase Enum(a|b|c)\n"
        );
    }

    #[test]
    fn a_row_without_kinds_is_adopted_once() {
        let mut l = parsed("counter 1 \ncounter--public 3 clicks:int\n");
        assert_eq!(l.record("counter", "", "-"), Ok(1));
        assert_eq!(l.record("counter--public", "clicks:int", "I64"), Ok(3));
        assert_eq!(rows(&l), "counter 1  -\ncounter--public 3 clicks:int I64\n");
        assert_eq!(parsed(&l.text()), l);
        // An optional plain enum was a number to the compiler that wrote such a row.
        let mut l = parsed("c--public 1 mode:Mode?\n");
        assert_eq!(
            l.record("c--public", "mode:Mode?", "Option(Enum(a|b))"),
            Ok(2)
        );
        // An optional enum with values was declared as it is now.
        let mut l = parsed("c--public 1 stop:Stop?\n");
        let kinds = "Option(Enum(never|after(t:F64)))";
        assert_eq!(l.record("c--public", "stop:Stop?", kinds), Ok(1));
    }

    #[test]
    fn the_next_version_is_one_past_the_highest() {
        // A version skipped, and a shape gone back to an older one.
        let mut l = parsed("c--public 1 a:int I64\nc--public 4 a:int,b:int I64;I64\n");
        assert_eq!(l.record("c--public", "a:int", "I64"), Ok(5));
        let mut l = parsed("c 65535 a:int I64\n");
        assert_eq!(l.record("c", "a:int", "I64"), Ok(65535));
        assert_eq!(
            l.record("c", "b:int", "I64"),
            Err("`c` has had 65535 saved shapes, the most a part can have".to_string())
        );
    }

    #[test]
    fn a_line_that_is_no_row_is_an_error_at_its_line() {
        let at = |text: &str| ShapeLedger::parse(text).unwrap_err().line;
        assert_eq!(at("counter 1 \n<<<<<<< HEAD\ncounter--public 1 a:int\n"), 2);
        assert_eq!(at("counter 1 \n=======\n"), 2);
        assert_eq!(at(">>>>>>> theirs\n"), 1);
        assert_eq!(at("counter one a:int\n"), 1);
        assert_eq!(at("counter 0 a:int\n"), 1);
        assert_eq!(at("counter 1 a:int I64 more\n"), 1);
        assert_eq!(at("counter\n"), 1);
        // Comments, blank lines and either kind of line end are fine; a part with
        // no fields may have lost its trailing space to an editor.
        let l = parsed("# a note\r\n\r\ncounter 1\r\ncounter--public 1 a:int I64\r\n");
        assert_eq!(l.rows("counter"), [(1, String::new())]);
        assert_eq!(
            l.newest("counter--public").unwrap().kinds.as_deref(),
            Some("I64")
        );
    }

    #[test]
    fn a_version_twice_is_one_row_or_an_error() {
        let l = parsed("c 1 a:int\nc 1 a:int I64\nc 1 a:int I64\n");
        assert_eq!(rows(&l), "c 1 a:int I64\n");
        let e =
            ShapeLedger::parse("c 1 a:int I64\nc 2 a:int,b:int I64;I64\nc 2 a:int,t:int I64;I64\n")
                .unwrap_err();
        assert_eq!(e.line, 3);
        assert!(
            e.message.starts_with(
                "version 2 of `c` is recorded twice, as `a:int,b:int` (line 2) and as `a:int,t:int`"
            ),
            "{e}"
        );
        let e = ShapeLedger::parse("c 1 p:Phase Enum(a|b)\nc 1 p:Phase Enum(a|b|c)\n").unwrap_err();
        assert!(
            e.message
                .contains("as `p:Phase Enum(a|b)` (line 1) and as `p:Phase Enum(a|b|c)`"),
            "{e}"
        );
        let e = ShapeLedger::parse("c 2 a:int\nc 1 b:int\n").unwrap_err();
        assert_eq!(
            (e.line, e.message.as_str()),
            (
                2,
                "version 1 of `c` comes after version 2 (line 1): a part's rows go from its oldest version to its newest"
            )
        );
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
