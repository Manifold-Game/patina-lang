//! The traits a mod's `pub` kinds of data hold [R9-1; the owner's decision,
//! 2026-12-05].
//!
//! A `pub` trait named as the type of a field that a `pub data` kind's records hold,
//! through any struct or enum they hold, is a value: any struct offering it, a
//! dependent's too (base-quests' `QuestReward`, which a game's `CoinReward` offers),
//! though no struct of the mod's own offers it. Without this a trait no struct
//! offers was a thing found in the world, which a data file can't hold, and its
//! field went to the engine's schema as a string, which a dependent's struct is not.
//!
//! Any other trait a kind of data holds, that no struct offers, is P0632: a data file
//! can't write a thing found in the world, and nothing else could fill the field.

use std::collections::{BTreeMap, BTreeSet};

use patina_syntax::{SyntaxNode, TextRange, ast};

use crate::diag::Diagnostic;
use crate::prelude::{AliasTypes, HostPrelude, alias_named};
use crate::ty::Ty;

/// The traits, by the name the mod holds them under, that a `pub data` kind's
/// records hold in a field, the mod's or a dependency's (its surface's), each `pub`.
/// Read from the syntax, before any struct is declared: whether such a trait is a
/// value decides what its fields are.
pub(crate) fn data_held(
    p: &HostPrelude,
    files: &[(&str, &SyntaxNode)],
    declared_as: &dyn Fn(&str, &str) -> String,
    aliases: &AliasTypes<'_>,
) -> BTreeSet<String> {
    let mut structs: BTreeMap<String, (&str, ast::StructItem<'_>)> = BTreeMap::new();
    let mut enums: BTreeMap<String, (&str, ast::EnumItem<'_>)> = BTreeMap::new();
    let mut todo: Vec<String> = Vec::new();
    for (file, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for s in sf.structs() {
            if let Some(n) = s.name() {
                structs
                    .entry(declared_as(file, &n.text))
                    .or_insert((*file, s));
            }
        }
        for e in sf.enums() {
            if let Some(n) = e.name() {
                enums
                    .entry(declared_as(file, &n.text))
                    .or_insert((*file, e));
            }
        }
        let records = p.words().items(sf, crate::surface::KindClass::Records);
        for d in records.filter(|d| d.is_pub()) {
            if let Some(n) = d.name() {
                todo.push(declared_as(file, &n.text));
            }
        }
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    while let Some(name) = todo.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let types: Vec<(&str, ast::TypeRef<'_>)> = if let Some((file, s)) = structs.get(&name) {
            s.fields().filter_map(|f| Some((*file, f.ty()?))).collect()
        } else if let Some((file, e)) = enums.get(&name) {
            e.cases()
                .flat_map(|c| c.params().collect::<Vec<_>>())
                .filter_map(|prm| Some((*file, prm.ty()?)))
                .collect()
        } else {
            continue;
        };
        for (file, t) in types {
            names_held(p, aliases, file, t, 0, &mut todo);
        }
    }
    p.traits
        .iter()
        .filter(|t| t.public && seen.contains(&t.name))
        .map(|t| t.name.clone())
        .collect()
}

/// The names written type `t` (in `file`) holds, as the mod holds them: its own, a
/// list's item's, a map's key's and value's, and what an alias spells out. A `ref`
/// holds a record's id, not the record.
fn names_held(
    p: &HostPrelude,
    aliases: &AliasTypes<'_>,
    file: &str,
    t: ast::TypeRef<'_>,
    depth: usize,
    out: &mut Vec<String>,
) {
    if t.is_ref() {
        return;
    }
    if t.is_map() || t.is_list() {
        for inner in [t.item(), t.map_value()].into_iter().flatten() {
            names_held(p, aliases, file, inner, depth, out);
        }
        return;
    }
    if let Some((at_file, at)) = alias_named(p, aliases, t) {
        if depth < aliases.len() {
            names_held(p, aliases, at_file, at, depth + 1, out);
        }
        return;
    }
    if let Some(named) = p.type_written(file, t) {
        out.push(named.to_string());
    }
}

/// P0632 for each field of a struct the mod's own kinds of data hold, through any
/// struct or enum, that holds a thing found in the world: a trait no struct offers,
/// which only a `pub` trait in a `pub` kind may be (a dependent's struct offers it).
pub(crate) fn things_in_data(p: &HostPrelude) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    let mut seen: Vec<Ty> = Vec::new();
    let mut todo: Vec<(Ty, bool)> = p
        .data_kinds
        .iter()
        .map(|k| (p.structs[k.root as usize].ty, k.public))
        .collect();
    // A kind of data whose records hold this type, `pub` or not: the first met.
    while let Some((ty, public)) = todo.pop() {
        if seen.contains(&ty) {
            continue;
        }
        seen.push(ty);
        match ty {
            Ty::Struct(_) => {
                let Some(s) = p.struct_of(ty) else { continue };
                if s.file.is_empty() || p.is_foreign(&s.name) {
                    continue;
                }
                for (i, (field, fty)) in s.shape().fields.iter().enumerate() {
                    // A `pub` struct's field of a trait that isn't `pub` is P0417
                    // already, whose fix (`pub trait`) makes it a value.
                    if let Some(t) = thing_in(*fty)
                        && (!s.public || p.traits[t as usize].public)
                    {
                        let at = s.field_ranges.get(i).copied().unwrap_or(s.name_range);
                        out.push((s.file.clone(), thing_error(p, t, field, public, at)));
                    }
                    reach(*fty, public, &mut todo);
                }
            }
            Ty::Payload(pl) => {
                for (_, fields) in &pl.cases {
                    for (_, fty) in fields {
                        reach(*fty, public, &mut todo);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The structs and enums a value of `ty` holds.
fn reach(ty: Ty, public: bool, todo: &mut Vec<(Ty, bool)>) {
    match ty {
        Ty::Opt(t) | Ty::List(t) => reach(*t, public, todo),
        Ty::Map(kv) => {
            reach(kv.0, public, todo);
            reach(kv.1, public, todo);
        }
        Ty::Struct(_) | Ty::Payload(_) => todo.push((ty, public)),
        _ => {}
    }
}

/// The trait of a thing found in the world a value of `ty` holds, if it holds one
/// itself (not through a struct, whose own fields say so).
fn thing_in(ty: Ty) -> Option<u16> {
    match ty {
        Ty::Thing(t) => Some(t),
        Ty::Opt(t) | Ty::List(t) => thing_in(*t),
        Ty::Map(kv) => thing_in(kv.0).or_else(|| thing_in(kv.1)),
        _ => None,
    }
}

fn thing_error(
    p: &HostPrelude,
    t: u16,
    field: &str,
    public_kind: bool,
    at: TextRange,
) -> Diagnostic {
    let name = &p.traits[t as usize].name;
    let bare = HostPrelude::bare(name);
    let d = Diagnostic::error(
        "P0632",
        at,
        format!(
            "`{field}` holds a `{bare}`, which no struct offers: a data file can't write a thing found in the world"
        ),
    );
    if p.is_foreign(name) {
        d.help(format!(
            "offer `{bare}` with a struct of this mod's, which a data file writes"
        ))
    } else if !public_kind {
        d.help(format!(
            "offer `{bare}` with a struct of this mod's; or make the kind `pub data` and the trait `pub trait {bare}`, so a mod that depends on this one offers it with a struct of its own"
        ))
    } else {
        d.help(format!(
            "make the trait `pub trait {bare}`, so a mod that depends on this one offers it with a struct of its own, or offer it with a struct here"
        ))
    }
}
