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

use patina_db::Analysis;
use patina_sema::Ty;
use patina_sema::data::{Node, Value};
use patina_syntax::TextRange;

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

/// Whether `rel` is a screen file.
fn is_screen(rel: &str) -> bool {
    rel.ends_with(".ui.ron")
}

fn found(a: &Analysis, rel: &str, text: &str, offset: u32) -> Option<(TextRange, Found)> {
    if is_screen(rel) {
        return in_screen(a, text, offset);
    }
    let under = rel.strip_prefix("data/")?;
    let kind = a
        .prelude
        .data_kinds
        .iter()
        .find(|k| patina_sema::data::is_entry_file(&k.dir, under))?;
    let root = a.prelude.structs.get(kind.root as usize)?;
    let node = patina_sema::data::read(text).ok()?;
    walk(a, &node, root.ty, offset)
}

/// A screen's binding under the cursor: its component, or its var.
fn in_screen(a: &Analysis, text: &str, offset: u32) -> Option<(TextRange, Found)> {
    let (path, range) = patina_manifold::screens::bound_paths(text)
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
        c.is_component() && c.foreign.is_none() && patina_sema::predict::snake(&c.name) == comp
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
                    a.prelude.structs.iter().find(|s| s.name == *n)?.ty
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
            let sig = a.prelude.structs.iter().find(|x| x.name == s)?;
            let Ty::Struct(shape) = sig.ty else {
                return None;
            };
            let (n, t) = shape.fields.get(i)?;
            let doc =
                nav::struct_field_def(a, &s, i).and_then(|(file, r)| nav::member_doc(a, &file, r));
            (format!("{s}.{n}: {}", t.name(&cx)), doc)
        }
        Found::Struct(s) => {
            let sig = a.prelude.structs.iter().find(|x| x.name == s)?;
            let doc = (!sig.file.is_empty())
                .then(|| nav::member_doc(a, &sig.file, sig.name_range))
                .flatten();
            (format!("struct {s}"), doc)
        }
        Found::Case(ty, case) => (format!("{}.{case}", ty.name(&cx)), None),
        Found::Asset(key, kind) => {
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
                format!("component {}", c.name),
                nav::member_doc(a, &c.file, c.name_range),
            )
        }
        Found::Var(ci, vi) => {
            let c = &a.components[ci];
            let v = &c.vars[vi];
            (
                format!("{}.{}", c.name, nav::var_sig(v, &cx)),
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
            let sig = a.prelude.structs.iter().find(|x| x.name == s)?;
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
            let sig = a.prelude.structs.iter().find(|x| x.name == s)?;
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
