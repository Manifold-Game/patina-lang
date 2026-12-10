//! A trait of things held in data [R9-1; stage 41].
//!
//! A field of a `value trait` holds any struct offering it, a dependent's too
//! (base-quests' `QuestReward`, which a game's `CoinReward` offers), so a data file
//! writes it as that struct. A field of any other trait holds a thing found in the
//! world, which a data file can't write: P0632, wherever a kind of data's records
//! hold it. Whether a trait is a value is its declaration's to say (`value trait`),
//! never what holds it, so every mod reads it alike.

use patina_syntax::TextRange;

use crate::diag::Diagnostic;
use crate::prelude::HostPrelude;
use crate::ty::Ty;

/// P0632 for each field of a struct the mod's own kinds of data hold, through any
/// struct or enum, that holds a thing found in the world: a trait not declared
/// `value trait`.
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
            "`{field}` holds a `{bare}`, a trait of things: a data file can't write a thing found in the world"
        ),
    );
    if !p.is_own_trait(t) {
        let by = if p.is_host_trait(t) {
            "the host".to_string()
        } else {
            format!("`{}`", p.trait_mod(t))
        };
        d.help(format!(
            "{by} declares `{bare}` a trait of things, which no struct offers: hold a value trait here, or a struct"
        ))
    } else if !public_kind {
        d.help(format!(
            "declare it `value trait {bare}`, so a struct offers it and a data file writes that struct"
        ))
    } else {
        d.help(format!(
            "declare it `pub value trait {bare}`, so a struct offers it, a dependent's too, and a data file writes that struct"
        ))
    }
}
