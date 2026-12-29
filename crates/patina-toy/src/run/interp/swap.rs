//! A swap on the interpreter tier: a world of the next version takes over from the
//! running one, as the built tiers' decoders carry their saved state. Each var is
//! carried by the rule they follow ([`patina_link::carry`]), its text and its lists'
//! and maps' rows copied into the new world's memory, a struct field by field, an
//! enum by its case's name, and a list or a map of them item by item; the paused
//! calls go over where the new build has their wait sites ([`World::take_tasks`],
//! M4).
//!
//! A part with nothing to carry starts at its starting value: the nearest default
//! around it, else the var's. An item of a list or a map has none of its own, so
//! with no default around such a part the item drops out ([`rows`]).

mod rows;

use patina_interp::Val;
use patina_interp::world::World;
use patina_link::carry::{self, Carry, UnitShape};
use patina_link::state::keyed::keyed;
use patina_sema::items::Const;
use patina_sema::{HostPrelude, Ty, UnitSig};

use rows::transfer;

/// A struct's fields, or an enum case's values: each name and type.
type Fields = [(String, Ty)];

/// A case an enum's flat values hold: its name, the values it carries and their
/// flat values.
type SavedCase<'v> = (String, Vec<(String, Ty)>, &'v [Val]);

/// The two builds' preludes: the old one reads a saved type, the new one a var's.
type Preludes<'p> = (&'p HostPrelude, &'p HostPrelude);

/// A value of `old` type, flat as `vals`, carried as `how` says into `new` type, its
/// parts by name ([`patina_link::carry`]): `start` is the new value's starting flat
/// values, which a part with nothing to carry keeps; none inside a list's or a map's
/// item, where such a part loses the item (none back).
fn carried(
    (old_ty, new_ty): (Ty, Ty),
    how: Carry,
    (vals, start): (&[Val], Option<&[Val]>),
    preludes: Preludes<'_>,
    (old, new): (&World<'_>, &mut World<'_>),
) -> Result<Option<Vec<Val>>, String> {
    match (how, new_ty) {
        (Carry::Same, t) if keyed(t) => by_name((old_ty, t), (vals, start), preludes, (old, new)),
        (Carry::Same, _) => transfer(old_ty, vals, (old, new)).map(Some),
        (Carry::IntToFloat, _) => Ok(Some(vec![Val::F64(vals[0].i64() as f64)])),
        (Carry::Optional, Ty::Opt(inner)) => {
            let niche = inner.has_niche();
            let inner_start = start.map(|s| if niche { s } else { &s[1..] });
            let v = carried(
                (old_ty, *inner),
                Carry::Same,
                (vals, inner_start),
                preludes,
                (old, new),
            )?;
            Ok(v.map(|v| {
                if niche {
                    v
                } else {
                    std::iter::once(Val::I32(1)).chain(v).collect()
                }
            }))
        }
        (Carry::Optional, other) => Err(format!("`{other}` is no optional")),
        (Carry::Inside(_), Ty::List(_) | Ty::Map(_)) => {
            rows::carried_rows((old_ty, new_ty), vals, preludes, (old, new)).map(Some)
        }
        // What an optional holds, or a value made one, widened too.
        (Carry::Inside(_), Ty::Opt(inner)) => {
            let (saved, vals) = match old_ty {
                Ty::Opt(t) if vals[0].i32() == 0 && !t.has_niche() => {
                    let mut none = vec![Val::I32(0)];
                    none.extend(zeros(*inner));
                    return Ok(Some(none));
                }
                Ty::Opt(t) if !t.has_niche() => (*t, &vals[1..]),
                t => (t, vals),
            };
            let v = rows::part((saved, *inner), vals, preludes, (old, new))?;
            Ok(v.map(|v| std::iter::once(Val::I32(1)).chain(v).collect()))
        }
        (Carry::Inside(from), other) => Err(format!("`{from}` is not widened to `{other}`")),
    }
}

/// The flat values of `ty` nothing reads: what an item's parts start from before
/// they are carried, all zero.
fn zeros(ty: Ty) -> Vec<Val> {
    patina_ir::lower::flat(ty)
        .into_iter()
        .map(Val::zero)
        .collect()
}

/// A struct, an enum, or a list or a map of them, of `old` type into one of `new`
/// type: a struct field by field, an enum by its case's name, a list or a map item
/// by item, as the built tiers' decoders read them.
fn by_name(
    (old_ty, new_ty): (Ty, Ty),
    (vals, start): (&[Val], Option<&[Val]>),
    preludes: Preludes<'_>,
    worlds: (&World<'_>, &mut World<'_>),
) -> Result<Option<Vec<Val>>, String> {
    match (old_ty, new_ty) {
        (Ty::Struct(o), Ty::Struct(n)) => {
            let defaults = preludes
                .1
                .struct_of(new_ty)
                .map(|sig| sig.defaults.clone())
                .unwrap_or_default();
            fields(
                (&o.fields, &n.fields, &defaults),
                (vals, start),
                preludes,
                worlds,
            )
        }
        (o @ (Ty::Enum(_) | Ty::Payload(_)), n @ (Ty::Enum(_) | Ty::Payload(_))) => {
            let kept = || start.map(<[Val]>::to_vec);
            let Some((case, saved, from)) = saved_case(o, vals, preludes.0) else {
                return Ok(kept());
            };
            let now = enum_cases(n, preludes.1);
            // By its name, else the case renamed from it (`rain was drizzle`).
            let enum_name = enum_name(n, preludes.1);
            let Some(ci) = now.iter().position(|(c, _)| *c == case).or_else(|| {
                now.iter()
                    .position(|(c, _)| carry::case_was(preludes.1, &enum_name, c).contains(&case))
            }) else {
                return Ok(kept());
            };
            let mut out = start.map_or_else(|| zeros(n), <[Val]>::to_vec);
            out[0] = Val::I32(ci as i32);
            let to = 1 + now[..ci].iter().map(|(_, fs)| width(fs)).sum::<usize>();
            let fs = &now[ci].1;
            let defaults = match n {
                Ty::Payload(_) => preludes.1.case_defaults(n, ci),
                _ => Vec::new(),
            };
            let got = fields(
                (&saved, fs, &defaults),
                (from, start.map(|s| &s[to..to + width(fs)])),
                preludes,
                worlds,
            )?;
            Ok(got.map(|got| {
                out.splice(to..to + width(fs), got);
                out
            }))
        }
        // Saved as `none`: `none`; else the value, into a `T` that is there.
        (Ty::Opt(o), Ty::Opt(n)) if n.has_niche() => match vals[0].i32() {
            -1 => Ok(Some(vec![Val::I32(-1)])),
            _ => by_name((*o, *n), (vals, start), preludes, worlds),
        },
        (Ty::Opt(o), Ty::Opt(n)) => match vals[0].i32() {
            0 => Ok(Some(
                std::iter::once(vals[0])
                    .chain(start.map_or_else(|| zeros(*n), |s| s[1..].to_vec()))
                    .collect(),
            )),
            _ => {
                let inner = by_name(
                    (*o, *n),
                    (&vals[1..], start.map(|s| &s[1..])),
                    preludes,
                    worlds,
                )?;
                Ok(inner.map(|v| std::iter::once(vals[0]).chain(v).collect()))
            }
        },
        (o @ (Ty::List(_) | Ty::Map(_)), n) => {
            rows::carried_rows((o, n), vals, preludes, worlds).map(Some)
        }
        (o, n) => Err(format!("`{o}` and `{n}` are not carried by name")),
    }
}

/// A struct's (or a case's) fields `old`, flat as `vals`, into the fields `new`,
/// each by its name: a field's default (`defaults`, by field), else its starting
/// values in `start`, is what a part with nothing to carry keeps; with neither (in a
/// list's or a map's item) the item is lost (none back).
fn fields(
    (old, new, defaults): (&Fields, &Fields, &[Option<Const>]),
    (vals, start): (&[Val], Option<&[Val]>),
    preludes: Preludes<'_>,
    (ow, nw): (&World<'_>, &mut World<'_>),
) -> Result<Option<Vec<Val>>, String> {
    let mut out = Vec::new();
    let mut at = 0;
    for (i, (name, t)) in new.iter().enumerate() {
        let n = width(&[(name.clone(), *t)]);
        let fresh = match defaults.get(i) {
            Some(Some(c)) => Some(default_vals(*t, c, nw)?),
            _ => start.map(|s| s[at..at + n].to_vec()),
        };
        at += n;
        let saved = old.iter().enumerate().find(|(_, (o, _))| o == name);
        let carried_one = match saved {
            None => None,
            Some((j, (_, ot))) => {
                let from = width(&old[..j]);
                let was = &vals[from..from + width(&old[j..=j])];
                let text = carry::saved_type(*ot, preludes.0);
                match carry::sources(*t, preludes.1)
                    .into_iter()
                    .find(|(s, _)| *s == text)
                {
                    Some((_, how)) => carried(
                        (*ot, *t),
                        how,
                        (was, fresh.as_deref()),
                        preludes,
                        (ow, &mut *nw),
                    )?,
                    None => None,
                }
            }
        };
        match carried_one.or(fresh) {
            Some(v) => out.extend(v),
            None => return Ok(None),
        }
    }
    Ok(Some(out))
}

/// A field's default `c`, of type `ty`, as flat values of `new`, its text put in
/// `new`'s memory, as the built tiers' decoders write it.
fn default_vals(ty: Ty, c: &Const, new: &mut World<'_>) -> Result<Vec<Val>, String> {
    use patina_link::start::Cell;
    let mut out = Vec::new();
    for cell in patina_link::start::cells(ty, c, None)? {
        match cell {
            Cell::I32(n) => out.push(Val::I32(n)),
            Cell::I64(n) => out.push(Val::I64(n)),
            Cell::F64(bits) => out.push(Val::F64(f64::from_bits(bits))),
            Cell::Text(bytes) => {
                let at = new
                    .put(&bytes)
                    .map_err(|e| format!("a field's default: {e:?}"))?;
                out.extend([Val::I32(at as i32), Val::I32(bytes.len() as i32)]);
            }
            Cell::List { stride, items } => {
                let mut bytes = Vec::new();
                for item in &items {
                    let mut row = default_cells(item, new)?;
                    row.resize(stride as usize / 8, Val::I32(0));
                    bytes.extend(rows::cell_bytes(&row));
                }
                let at = match bytes.is_empty() {
                    true => 0,
                    false => new
                        .put(&bytes)
                        .map_err(|e| format!("a field's default: {e:?}"))?,
                };
                out.extend([Val::I32(at as i32), Val::I32(items.len() as i32)]);
            }
        }
    }
    Ok(out)
}

/// A list default's item's cells as flat values of `new`, its text put in `new`'s
/// memory.
fn default_cells(
    cells: &[patina_link::start::Cell],
    new: &mut World<'_>,
) -> Result<Vec<Val>, String> {
    use patina_link::start::Cell;
    let mut out = Vec::new();
    for cell in cells {
        match cell {
            Cell::I32(n) => out.push(Val::I32(*n)),
            Cell::I64(n) => out.push(Val::I64(*n)),
            Cell::F64(bits) => out.push(Val::F64(f64::from_bits(*bits))),
            Cell::Text(bytes) => {
                let at = new
                    .put(bytes)
                    .map_err(|e| format!("a field's default: {e:?}"))?;
                out.extend([Val::I32(at as i32), Val::I32(bytes.len() as i32)]);
            }
            Cell::List { .. } => out.extend([Val::I32(0), Val::I32(0)]),
        }
    }
    Ok(out)
}

/// The name of enum type `ty`, whose renamed cases [`carry::case_was`] finds.
fn enum_name(ty: Ty, prelude: &HostPrelude) -> String {
    match ty {
        Ty::Payload(p) => p.name.clone(),
        Ty::Enum(i) => prelude
            .enums
            .get(usize::from(i))
            .map_or(String::new(), |e| e.name.clone()),
        _ => String::new(),
    }
}

/// The flat values the fields take.
fn width(fields: &Fields) -> usize {
    fields
        .iter()
        .map(|(_, t)| patina_ir::lower::flat(*t).len())
        .sum()
}

/// An enum's cases, each with the values it carries (none for a plain enum's).
fn enum_cases(ty: Ty, prelude: &HostPrelude) -> Vec<(String, Vec<(String, Ty)>)> {
    match ty {
        Ty::Payload(p) => p.cases.clone(),
        Ty::Enum(i) => prelude
            .enums
            .get(usize::from(i))
            .map(|e| e.cases.iter().map(|c| (c.clone(), Vec::new())).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// The case an enum's flat values `vals` hold: its name, the values it carries and
/// their flat values.
fn saved_case<'v>(ty: Ty, vals: &'v [Val], prelude: &HostPrelude) -> Option<SavedCase<'v>> {
    let cases = enum_cases(ty, prelude);
    let ci = usize::try_from(vals[0].i32()).ok()?;
    let (case, fs) = cases.get(ci)?.clone();
    let from = 1 + cases[..ci].iter().map(|(_, fs)| width(fs)).sum::<usize>();
    let w = width(&fs);
    Some((case, fs, vals.get(from..from + w).unwrap_or(&[])))
}

/// Each var of the new world's units (`new`: the units, the world) given what the
/// old one's hold, as the built tiers' decoders carry it; a var with nothing to
/// carry keeps its starting value.
pub(super) fn carry_vars(
    (old_units, old): (&[UnitSig], &World<'_>),
    (new_units, new): (&[UnitSig], &mut World<'_>),
) -> Result<(), String> {
    let (oc, nc) = (old.mod_, new.mod_);
    for u in new_units {
        let Some(ou) = old_units.iter().find(|o| o.name == u.name) else {
            continue;
        };
        let (was, now) = (
            UnitShape::of(ou, &oc.prelude),
            UnitShape::of(u, &nc.prelude),
        );
        for (v, shape) in u.vars.iter().zip(&now.vars) {
            let Some(saved) = shape.saved_in(&was) else {
                continue;
            };
            let Some(how) = shape.how(saved) else {
                continue;
            };
            let Some(old_ty) = ou.vars.iter().find(|o| o.name == saved.name).map(|o| o.ty) else {
                continue;
            };
            let vals = old.var(&ou.name, &saved.name);
            let start = new.var(&u.name, &v.name);
            let vals = carried(
                (old_ty, v.ty),
                how,
                (&vals, Some(&start)),
                (&oc.prelude, &nc.prelude),
                (old, new),
            )?
            .unwrap_or(start);
            new.set_var(&u.name, &v.name, &vals);
        }
    }
    Ok(())
}
