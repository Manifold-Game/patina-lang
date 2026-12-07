//! Hover and definition in a mod's data and screen files [Q2, C5].
//!
//! - **Screens** (`.ui.ron`): a bound path (`me/game:quest_progress.open`) names a
//!   component of the mod and its var: the hover says the var's declaration and doc,
//!   the definition goes to it.
//! - **Data files** of a kind the mod declares (`pub data Chapter in "quests/"`): the
//!   file is read as the checker reads it (`patina_sema::data::read`) and walked with
//!   the kind's struct, so a field's name is that struct's field (its type and doc;
//!   its declaration), a record's name its struct, a case its enum's, and an asset
//!   key says its kind.
//! - **Block definitions** (the files `data/declarations/blocks.ron` lists): what the
//!   checker reads of one ([`patina_sema::blocks::BlockDef`]). A property, where it is
//!   declared and where a state's or a part's `when` names it, hovers as `block.stage`
//!   does in the script (its values, and what switches on it); a `settings` key hovers
//!   with the script's setting it gives a value; the key with the script typed from it;
//!   a state's loot table with whether the catalog has it. Completion offers a `when`'s
//!   properties and their values, the script's settings and the loot tables.

use patina_db::Analysis;
use patina_sema::Ty;
use patina_sema::blocks::{BlockDef, PropKind};
use patina_sema::data::{Node, Value};
use patina_sema::items::UnitSig;
use patina_syntax::TextRange;

use crate::complete::{Item, kind};
use crate::nav::{self, Decl, Hover, Place, holds};

/// What the cursor is on in a data or screen file.
enum Found {
    /// A struct's field, by the struct's name and the field's index.
    Field(String, usize),
    /// A struct named by a record (`Objective(…)`).
    Struct(String),
    /// An enum's case.
    Case(Ty, String),
    /// An asset key, with the kind the field takes.
    Asset(String, Option<String>),
    /// A component of the mod (a screen's binding).
    Component(usize),
    /// A component's var (a screen's binding).
    Var(usize, usize),
    /// A block definition's property, by the definition's key and its index.
    Prop(String, usize),
    /// A setting a block definition gives a value, by the definition's key.
    BlockSetting(String, String),
    /// A block definition's key.
    Block(String),
}

/// Whether `rel` is one of the host's view files ([`patina_backend::DataFiles::is_view`]).
pub(crate) fn is_view(a: &Analysis, rel: &str) -> bool {
    a.backend.data_files().is_some_and(|d| d.is_view(rel))
}

fn found(a: &Analysis, rel: &str, text: &str, offset: u32) -> Option<(TextRange, Found)> {
    if is_view(a, rel) {
        return in_view(a, text, offset);
    }
    if let Some(def) = block_file(a, rel) {
        return in_block(def, offset);
    }
    let under = rel.strip_prefix("data/")?;
    let kind = patina_sema::data::kinds(&a.prelude)
        .find(|k| patina_sema::data::is_entry_file(&k.dir, under))?;
    let root = a.prelude.structs.get(kind.root as usize)?;
    let node = patina_sema::data::read(text).ok()?;
    walk(a, &node, root.ty, offset)
}

/// The mod's block definition in `rel`, as the checker read it.
fn block_file<'a>(a: &'a Analysis, rel: &str) -> Option<&'a BlockDef> {
    a.assets.blocks().find(|b| b.file == rel)
}

/// The block component typed from definition `key`: its script [B1].
fn block_component<'a>(a: &'a Analysis, key: &str) -> Option<&'a UnitSig> {
    a.components.iter().find(|c| {
        c.foreign.is_none()
            && c.block()
                .and_then(|b| b.def.as_ref())
                .is_some_and(|d| d.key == key)
    })
}

/// What the cursor is on in a block definition [B2; blocks E6].
fn in_block(def: &BlockDef, offset: u32) -> Option<(TextRange, Found)> {
    let key = || def.key.clone();
    if holds(def.key_range, offset) {
        return Some((def.key_range, Found::Block(key())));
    }
    if let Some(i) = def.properties.iter().position(|p| holds(p.range, offset)) {
        return Some((def.properties[i].range, Found::Prop(key(), i)));
    }
    let whens = def.states.iter().map(|s| &s.when).chain(&def.parts);
    for w in whens {
        for p in &w.props {
            for r in [p.name_range, p.value_range] {
                if holds(r, offset) {
                    let (i, _) = def.prop(&p.name)?;
                    return Some((r, Found::Prop(key(), i)));
                }
            }
        }
    }
    for st in &def.states {
        if let Some((table, r)) = &st.loot
            && holds(*r, offset)
        {
            return Some((*r, Found::Asset(table.clone(), Some("loot_table".into()))));
        }
    }
    def.settings
        .iter()
        .find(|s| holds(s.name_range, offset))
        .map(|s| (s.name_range, Found::BlockSetting(key(), s.name.clone())))
}

/// A screen's binding under the cursor: its component, or its var.
fn in_view(a: &Analysis, text: &str, offset: u32) -> Option<(TextRange, Found)> {
    let (path, range) = a
        .backend
        .data_files()?
        .view_bindings(text)
        .into_iter()
        .find(|(_, r)| holds(*r, offset))?;
    let prefix = format!("{}:", a.mod_id);
    // `all(game:score, by: points)` names a component; a path names one and a var.
    let inner = path.strip_prefix("all(").unwrap_or(&path);
    let at = inner.find(&prefix)?;
    let start = range.start + (path.len() - inner.len()) as u32 + at as u32;
    let rest = &inner[at + prefix.len()..];
    let comp_len = rest
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let comp = &rest[..comp_len];
    let ci = a.components.iter().position(|c| {
        c.is_attached() && c.foreign.is_none() && patina_sema::items::snake(&c.name) == comp
    })?;
    let comp_range = TextRange::new(start, start + (prefix.len() + comp_len) as u32);
    if holds(comp_range, offset) {
        return Some((comp_range, Found::Component(ci)));
    }
    let var_text = rest[comp_len..].strip_prefix('.')?;
    let var_len = var_text
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(var_text.len());
    let var = &var_text[..var_len];
    let var_start = comp_range.end + 1;
    let var_range = TextRange::new(var_start, var_start + var_len as u32);
    let vi = a.components[ci].vars.iter().position(|v| v.name == var)?;
    holds(var_range, offset).then_some((var_range, Found::Var(ci, vi)))
}

/// The component or var a screen's binding names under the cursor, and the range of
/// its name there: what a rename renames [C5].
pub(crate) fn view_binding(
    a: &Analysis,
    text: &str,
    offset: u32,
) -> Option<(TextRange, crate::rename::What)> {
    match in_view(a, text, offset)? {
        (r, Found::Component(ci)) => Some((r, crate::rename::What::Component(ci))),
        (r, Found::Var(ci, vi)) => Some((r, crate::rename::What::Var(ci, vi))),
        _ => None,
    }
}

/// What `node`, a value of type `ty`, has under the cursor.
fn walk(a: &Analysis, node: &Node, ty: Ty, offset: u32) -> Option<(TextRange, Found)> {
    if !holds(node.range, offset) {
        return None;
    }
    let ty = match ty {
        Ty::Opt(t) => *t,
        t => t,
    };
    match &node.value {
        Value::Record { name, fields } => {
            // A record named for a struct (a trait's field filled by one), or of the
            // field's struct.
            let s = match name {
                Some((n, r)) => {
                    if holds(*r, offset) {
                        return Some((*r, Found::Struct(n.clone())));
                    }
                    a.prelude.structs.iter().rev().find(|s| s.name == *n)?.ty
                }
                None => ty,
            };
            let Ty::Struct(shape) = s else { return None };
            for (fname, frange, value) in fields {
                let Some((i, fty)) = shape.field(fname) else {
                    continue;
                };
                if holds(*frange, offset) {
                    return Some((*frange, Found::Field(shape.name.clone(), i)));
                }
                if let Some(f) = walk(a, value, fty, offset) {
                    return Some(f);
                }
            }
            None
        }
        Value::Call { name, items } => {
            // `Some(x)`: the value inside.
            if name.0 == "Some" {
                return items.iter().find_map(|i| walk(a, i, ty, offset));
            }
            None
        }
        Value::List(items) => {
            let item = ty.item()?;
            items.iter().find_map(|i| walk(a, i, item, offset))
        }
        Value::Str(s) => {
            let kind = crate::complete::asset_kind(a, ty);
            kind.is_some().then(|| {
                (
                    node.inner(),
                    Found::Asset(s.trim_start_matches('@').to_string(), kind),
                )
            })
        }
        Value::Ident(case) => nav::cases_of(a, ty)
            .filter(|(_, cases)| cases.iter().any(|(c, _)| c == case))
            .map(|_| (node.range, Found::Case(ty, case.clone()))),
        _ => None,
    }
}

/// The hover in a data or screen file.
pub fn hover(a: &Analysis, rel: &str, text: &str, offset: u32) -> Option<Hover> {
    let (range, f) = found(a, rel, text, offset)?;
    let cx = a.names();
    let (sig, doc) = match f {
        Found::Field(s, i) => {
            let sig = a.prelude.structs.iter().rev().find(|x| x.name == s)?;
            let Ty::Struct(shape) = sig.ty else {
                return None;
            };
            let (n, t) = shape.fields.get(i)?;
            let doc =
                nav::struct_field_def(a, &s, i).and_then(|(file, r)| nav::member_doc(a, &file, r));
            (format!("{s}.{n}: {}", t.name(&cx)), doc)
        }
        Found::Struct(s) => {
            let sig = a.prelude.structs.iter().rev().find(|x| x.name == s)?;
            let doc = (!sig.file.is_empty())
                .then(|| nav::member_doc(a, &sig.file, sig.name_range))
                .flatten();
            (format!("struct {s}"), doc)
        }
        Found::Case(ty, case) => (format!("{}.{case}", ty.name(&cx)), None),
        Found::Asset(key, kind) => {
            // A data file names a tag by its engine key; the catalog, as code does
            // [item 657].
            let key = match kind.as_deref() {
                Some("tag") => patina_sema::items::tag_source_key(&key),
                _ => key,
            };
            let said = match kind {
                Some(k) if a.assets.has(&key, &k) => format!("A `{k}` the catalog has"),
                Some(k) => format!("The catalog has no `{k}` `{key}`"),
                None => String::new(),
            };
            (format!("@{key}"), Some(said))
        }
        Found::Component(ci) => {
            let c = &a.components[ci];
            (
                format!(
                    "{} {}",
                    nav::kind_word(&a.prelude.surface, &c.holder),
                    c.name
                ),
                nav::member_doc(a, &c.file, c.name_range),
            )
        }
        Found::Var(ci, vi) => {
            let c = &a.components[ci];
            let v = &c.vars[vi];
            (
                format!("{}.{}", c.name, nav::var_sig(v, &cx, &a.prelude.surface)),
                nav::member_doc(a, &c.file, v.name_range),
            )
        }
        Found::Prop(key, i) => {
            let def = a.assets.block_def(&key)?;
            let p = def.properties.get(i)?;
            // As the script reads it: a property that names its values isn't read
            // there (P0463), and says its values instead of a type.
            let ty = match p.kind {
                PropKind::Int { .. } => Ty::Int,
                PropKind::Bool => Ty::Bool,
                PropKind::Enum(_) => Ty::Str,
            };
            let (sig, doc) = patina_sema::blocks::prop_sig(def, i, ty, &cx);
            let sig = match &p.kind {
                PropKind::Enum(cases) => format!("block.{}: {}", p.name, cases.join(" | ")),
                _ => sig?,
            };
            let doc = doc.map(|d| format!("{d}\n\nIts default is `{}`.", p.default));
            (sig, doc)
        }
        Found::BlockSetting(key, name) => {
            let Some(c) = block_component(a, &key) else {
                return Some(Hover {
                    range,
                    markdown: format!(
                        "No script is typed from `{key}`: its settings are the engine's to read."
                    ),
                });
            };
            let s = c.settings.iter().find(|s| s.name == name)?;
            let mut doc = format!("A setting of `block {}`.", c.name);
            if let Some(d) = nav::setting_doc(c, s) {
                doc.push_str("\n\n");
                doc.push_str(&d);
            }
            doc.push_str(&format!(
                "\n\nThis definition gives it its value, in place of the script's `{}`.",
                s.init_text
            ));
            (nav::setting_sig(s, &cx), Some(doc))
        }
        Found::Block(key) => {
            let doc = match block_component(a, &key) {
                Some(c) => format!(
                    "Typed from this definition: `block {}` ({}).",
                    c.name,
                    c.file.rsplit('/').next().unwrap_or(&c.file)
                ),
                None => "No script is typed from this definition.".to_string(),
            };
            (format!("block @{key}"), Some(doc))
        }
    };
    let mut markdown = nav::code(&sig);
    if let Some(d) = doc.filter(|d| !d.is_empty()) {
        markdown.push_str("\n\n");
        markdown.push_str(&d);
    }
    Some(Hover { range, markdown })
}

/// The definition in a data or screen file.
pub fn definition(a: &Analysis, rel: &str, text: &str, offset: u32) -> Option<Place> {
    let (_, f) = found(a, rel, text, offset)?;
    let own = |file: &str| a.files[..a.own_files].iter().any(|(p, ..)| p == file);
    match f {
        Found::Field(s, i) => {
            let sig = a.prelude.structs.iter().rev().find(|x| x.name == s)?;
            if own(&sig.file) {
                let (file, range) = nav::struct_field_def(a, &s, i)?;
                return Some(Place::Mod(file, range));
            }
            let Ty::Struct(shape) = sig.ty else {
                return None;
            };
            let field = shape.fields.get(i)?.0.clone();
            outside(a, &s, Decl::Member(s.clone(), field))
        }
        Found::Struct(s) => {
            let sig = a.prelude.structs.iter().rev().find(|x| x.name == s)?;
            if own(&sig.file) {
                return Some(Place::Mod(sig.file.clone(), sig.name_range));
            }
            outside(a, &s, Decl::Type(s.clone()))
        }
        Found::Case(ty, case) => {
            let name = ty.name(&a.names());
            outside(a, &name, Decl::Case(name.clone(), case))
        }
        Found::Asset(..) => None,
        Found::Component(ci) => {
            let c = &a.components[ci];
            Some(Place::Mod(c.file.clone(), c.name_range))
        }
        Found::Var(ci, vi) => {
            let c = &a.components[ci];
            Some(Place::Mod(c.file.clone(), c.vars[vi].name_range))
        }
        Found::Prop(key, i) => {
            let def = a.assets.block_def(&key)?;
            Some(Place::Mod(def.file.clone(), def.properties.get(i)?.range))
        }
        Found::BlockSetting(key, name) => {
            let c = block_component(a, &key)?;
            let s = c.settings.iter().find(|s| s.name == name)?;
            Some(Place::Mod(c.file.clone(), s.name_range))
        }
        Found::Block(key) => {
            let c = block_component(a, &key)?;
            Some(Place::Mod(c.file.clone(), c.name_range))
        }
    }
}

/// What stands open before the cursor in a data file being typed.
#[derive(Debug, PartialEq)]
enum Open {
    /// A record: the struct it names (`Collect(`), none for `(`; the fields it has
    /// written; the label whose value is being typed (`count:`), none where a field's
    /// name goes. `Some(` is a record named `Some`, whose inside is a value.
    Record {
        name: Option<String>,
        written: Vec<String>,
        label: Option<String>,
    },
    List,
}

/// The text before the cursor, read without needing it to be whole: what is open,
/// and whether the cursor is in a string (where its content starts).
#[derive(Debug, PartialEq)]
struct Before {
    open: Vec<Open>,
    in_string: Option<usize>,
}

/// Read `text[..at]` for completion: strings, comments and brackets kept apart, nothing
/// required to close. `None` in a comment.
fn before(text: &str, at: usize) -> Option<Before> {
    let b = text.as_bytes();
    let at = at.min(b.len());
    let mut open: Vec<Open> = Vec::new();
    // The word just read, which a `(` names or a `:` labels.
    let mut word: Option<String> = None;
    let mut i = 0;
    while i < at {
        let c = b[i];
        match c {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let end = text[i..].find('\n').map_or(b.len(), |n| i + n);
                if end >= at {
                    return None;
                }
                i = end;
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let end = text[i + 2..].find("*/").map(|n| i + 2 + n + 2);
                match end {
                    Some(e) if e <= at => i = e,
                    _ => return None,
                }
                continue;
            }
            b'"' => {
                let mut j = i + 1;
                while j < at && b[j] != b'"' {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                if j >= at {
                    return Some(Before {
                        open,
                        in_string: Some(i + 1),
                    });
                }
                word = None;
                i = j + 1;
                continue;
            }
            b'(' => open.push(Open::Record {
                name: word.take(),
                written: Vec::new(),
                label: None,
            }),
            b'[' => {
                word = None;
                open.push(Open::List);
            }
            b':' => {
                if let (Some(w), Some(Open::Record { written, label, .. })) =
                    (word.take(), open.last_mut())
                {
                    written.push(w.clone());
                    *label = Some(w);
                }
            }
            b',' => {
                word = None;
                if let Some(Open::Record { label, .. }) = open.last_mut() {
                    *label = None;
                }
            }
            b')' | b']' => {
                word = None;
                open.pop();
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = i;
                while i < at && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                word = Some(text[start..i].to_string());
                continue;
            }
            c if c.is_ascii_whitespace() => {}
            _ => word = None,
        }
        i += 1;
    }
    Some(Before {
        open,
        in_string: None,
    })
}

/// What a value wanted at the cursor is, from the kind's root through what is open.
enum Wanted {
    /// A field's name, in the record of this struct; the fields written.
    Field(Ty, Vec<String>),
    /// A value of this type.
    Value(Ty),
}

fn wanted(a: &Analysis, root: Ty, open: &[Open]) -> Option<Wanted> {
    let unopt = |t: Ty| match t {
        Ty::Opt(inner) => *inner,
        t => t,
    };
    let mut ty = root;
    for (k, frame) in open.iter().enumerate() {
        let last = k + 1 == open.len();
        match frame {
            Open::List => ty = unopt(ty).item()?,
            Open::Record {
                name,
                written,
                label,
            } => {
                let inner = unopt(ty);
                // `Some(…)`: its inside is the optional's value.
                if name.as_deref() == Some("Some") {
                    ty = inner;
                    continue;
                }
                let record = match name {
                    Some(n) => a.prelude.structs.iter().rev().find(|s| s.name == *n)?.ty,
                    None => inner,
                };
                let Ty::Struct(shape) = record else {
                    return None;
                };
                match label {
                    None if last => return Some(Wanted::Field(record, written.clone())),
                    None => return None,
                    Some(l) => ty = shape.field(l)?.1,
                }
            }
        }
    }
    Some(Wanted::Value(ty))
}

/// Completion in a data file of a kind the mod declares [Q2; criterion 5]: where the
/// cursor's word starts, and what goes there (docs/compiler-architecture.md,
/// "Completion in data files"). Screens are not completed.
/// The keys a data file may write for an asset of kind `kind`: a tag's as the engine
/// knows it (`game:visits`), which is what data names it by [item 657].
fn data_assets(a: &Analysis, kind: &str) -> Vec<Item> {
    let mut items = crate::complete::assets(a, Some(kind));
    if kind == "tag" {
        for i in &mut items {
            i.label = patina_sema::items::tag_engine_key(&i.label);
        }
    }
    items
}

pub fn completion(a: &Analysis, rel: &str, text: &str, offset: u32) -> Option<(u32, Vec<Item>)> {
    if is_view(a, rel) {
        return None;
    }
    if let Some(def) = block_file(a, rel) {
        return block_completion(a, def, text, offset);
    }
    let under = rel.strip_prefix("data/")?;
    let data_kind = patina_sema::data::kinds(&a.prelude)
        .find(|k| patina_sema::data::is_entry_file(&k.dir, under))?;
    let root = a.prelude.structs.get(data_kind.root as usize)?.ty;
    let at = offset as usize;
    let seen = before(text, at)?;
    let cx = a.names();
    let b = text.as_bytes();
    // The word being typed: from its first letter to the cursor.
    let mut from = at.min(b.len());
    while from > 0 && (b[from - 1].is_ascii_alphanumeric() || b[from - 1] == b'_') {
        from -= 1;
    }
    let items = match wanted(a, root, &seen.open)? {
        Wanted::Field(Ty::Struct(shape), written) => shape
            .fields
            .iter()
            .filter(|(n, _)| !written.contains(n))
            .map(|(n, t)| Item::new(n.clone(), kind::FIELD, format!("{n}: {}", t.name(&cx))))
            .collect(),
        Wanted::Field(..) => return None,
        Wanted::Value(ty) => {
            if let Some(start) = seen.in_string {
                // Inside a string: an asset's key, of the kind the value takes.
                let k = crate::complete::asset_kind(a, ty)?;
                return Some((start as u32, data_assets(a, &k)));
            }
            let mut items = Vec::new();
            let inner = match ty {
                Ty::Opt(inner) => {
                    items.push(Item::new("None", kind::VALUE, ty.name(&cx)));
                    items.push(Item::new("Some", kind::VALUE, ty.name(&cx)));
                    *inner
                }
                t => t,
            };
            match inner {
                Ty::Struct(shape) => {
                    items.push(Item::new(
                        shape.name.clone(),
                        kind::STRUCT,
                        format!("struct {}", shape.name),
                    ));
                }
                Ty::Trait(t) => {
                    let tname = a
                        .prelude
                        .traits
                        .get(t as usize)
                        .map(|x| x.name.clone())
                        .unwrap_or_default();
                    items.extend(
                        patina_sema::data::offering(&a.prelude, data_kind.origin.as_deref(), t)
                            .into_iter()
                            .map(|s| {
                                Item::new(
                                    s.name.clone(),
                                    kind::STRUCT,
                                    format!("struct {}: {tname}", s.name),
                                )
                            }),
                    );
                }
                Ty::Bool => {
                    items.push(Item::new("true", kind::VALUE, "bool"));
                    items.push(Item::new("false", kind::VALUE, "bool"));
                }
                t if nav::cases_of(a, t).is_some() => items.extend(crate::complete::cases(a, t)),
                t => {
                    // An asset outside its quotes: the key, quoted.
                    if let Some(k) = crate::complete::asset_kind(a, t) {
                        items.extend(data_assets(a, &k).into_iter().map(|mut i| {
                            i.label = format!("\"{}\"", i.label);
                            i
                        }));
                    }
                }
            }
            items
        }
    };
    Some((from as u32, items))
}

/// A declaration of no data file: the mod's own script (an enum's case), a
/// dependency's, or the host's.
fn outside(a: &Analysis, owner: &str, decl: Decl) -> Option<Place> {
    if let Decl::Case(e, c) = &decl {
        for (path, _, parse) in &a.files[..a.own_files] {
            if let Some(r) = nav::find_decl(&parse.tree, &Decl::Case(e.clone(), c.clone())) {
                return Some(Place::Mod(path.clone(), r));
            }
        }
    }
    match a.prelude.origins.get(owner) {
        Some(m) => Some(Place::Dep(m.clone(), decl)),
        None => Some(Place::Prelude(decl)),
    }
}

#[cfg(test)]
#[path = "../tests/src/data_test.rs"]
mod tests;

/// Where a string being typed in a block definition stands [B2; blocks E6]: the
/// field whose bracket holds it (`props`, `settings`, `loot`), and, in a map, the
/// key its value goes with (none where a key goes).
#[derive(Debug, PartialEq)]
struct InBlock {
    field: Option<String>,
    /// The bracket that holds it: `{`, `(` or `[`.
    bracket: u8,
    /// In a map, after a key's `:`: that key (`None` inside when it isn't a
    /// string). `None` where a key goes, or outside a map.
    key: Option<Option<String>>,
    /// Where the string's content starts.
    from: usize,
}

/// Read `text[..at]` for a string being typed in a block definition. `None` when
/// the cursor isn't in a string, or is in a comment.
fn in_block_string(text: &str, at: usize) -> Option<InBlock> {
    struct Frame {
        bracket: u8,
        field: Option<String>,
        key: Option<String>,
        after_colon: bool,
    }
    let b = text.as_bytes();
    let at = at.min(b.len());
    let mut stack: Vec<Frame> = Vec::new();
    let mut word: Option<String> = None;
    let mut label: Option<String> = None;
    let mut i = 0;
    while i < at {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let end = text[i..].find('\n').map_or(b.len(), |n| i + n);
                if end >= at {
                    return None;
                }
                i = end;
                continue;
            }
            b'"' => {
                let mut j = i + 1;
                while j < at && b[j] != b'"' {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                if j >= at {
                    let top = stack.last()?;
                    // In a map, past a key's `:`: that key's value.
                    let key = (top.bracket == b'{' && top.after_colon).then(|| top.key.clone());
                    return Some(InBlock {
                        field: top.field.clone(),
                        bracket: top.bracket,
                        key,
                        from: i + 1,
                    });
                }
                if let Some(top) = stack.last_mut()
                    && top.bracket == b'{'
                    && !top.after_colon
                {
                    top.key = Some(text[i + 1..j].to_string());
                }
                word = None;
                i = j + 1;
                continue;
            }
            c @ (b'(' | b'[' | b'{') => {
                word = None;
                stack.push(Frame {
                    bracket: c,
                    field: label.take(),
                    key: None,
                    after_colon: false,
                });
            }
            b':' => match stack.last_mut() {
                Some(top) if top.bracket == b'{' => top.after_colon = true,
                _ => label = word.take(),
            },
            b',' => {
                word = None;
                label = None;
                if let Some(top) = stack.last_mut()
                    && top.bracket == b'{'
                {
                    top.after_colon = false;
                    top.key = None;
                }
            }
            b')' | b']' | b'}' => {
                word = None;
                label = None;
                stack.pop();
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = i;
                while i < at && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                let w = text[start..i].to_string();
                // `loot: Some(`: the field's label goes on to the bracket `Some` opens.
                if w != "Some" {
                    word = Some(w);
                }
                continue;
            }
            c if c.is_ascii_whitespace() => {}
            _ => word = None,
        }
        i += 1;
    }
    None
}

/// Completion in a block definition [B2; blocks E6]: in a `when`'s `props` a
/// property's name or one of its values, in `settings` a setting of the script
/// typed from it, in a state's `loot` a loot table.
fn block_completion(
    a: &Analysis,
    def: &BlockDef,
    text: &str,
    offset: u32,
) -> Option<(u32, Vec<Item>)> {
    let at = in_block_string(text, offset as usize)?;
    let cx = a.names();
    let items = match (at.field.as_deref(), at.bracket, &at.key) {
        (Some("props"), b'{', None) => def
            .properties
            .iter()
            .map(|p| Item::new(p.name.clone(), kind::PROPERTY, p.kind.words()))
            .collect(),
        (Some("props"), b'{', Some(Some(name))) => {
            let (_, p) = def.prop(name)?;
            match &p.kind {
                PropKind::Bool => vec!["true".to_string(), "false".to_string()],
                // A long range is left to the author past its first 64.
                PropKind::Int { min, max } => {
                    (*min..=*max).take(64).map(|n| n.to_string()).collect()
                }
                PropKind::Enum(cases) => cases.clone(),
            }
            .into_iter()
            .map(|v| Item::new(v, kind::VALUE, format!("{}: {}", p.name, p.kind.words())))
            .collect()
        }
        (Some("settings"), b'{', None) => {
            let c = block_component(a, &def.key)?;
            c.settings
                .iter()
                .filter(|s| !def.settings.iter().any(|g| g.name == s.name))
                .map(|s| {
                    Item::new(s.name.clone(), kind::FIELD, nav::setting_sig(s, &cx))
                        .doc(nav::setting_doc(c, s))
                })
                .collect()
        }
        (Some("loot"), b'(', _) => data_assets(a, "loot_table"),
        _ => return None,
    };
    Some((at.from as u32, items))
}
