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
//!
//! A host's own data files (Manifold's block definitions) are its editor plug-in's:
//! the server asks [`crate::Mods::data_file_is_own`] first, and then the plug-in's
//! hover, definition and completion ([`crate::Mods::data_hover`]) in place of these.

use patina_db::Analysis;
use patina_sema::Ty;
use patina_sema::data::{Node, Value};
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
}

/// Whether `rel` is one of the host's view files ([`patina_backend::DataFiles::is_view`]).
pub(crate) fn is_view(a: &Analysis, rel: &str) -> bool {
    a.backend.data_files().is_some_and(|d| d.is_view(rel))
}

fn found(a: &Analysis, rel: &str, text: &str, offset: u32) -> Option<(TextRange, Found)> {
    if is_view(a, rel) {
        return in_view(a, text, offset);
    }
    let under = rel.strip_prefix("data/")?;
    let kind = patina_sema::data::kinds(&a.prelude)
        .find(|k| patina_sema::data::is_entry_file(&k.dir, under))?;
    let root = a.prelude.structs.get(kind.root as usize)?;
    let node = patina_sema::data::read(text).ok()?;
    walk(a, &node, root.ty, offset)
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
/// The assets of `kind` a data file's string takes: the catalog's keys, a tag's as
/// the engine writes it.
pub fn data_assets(a: &Analysis, kind: &str) -> Vec<Item> {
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
