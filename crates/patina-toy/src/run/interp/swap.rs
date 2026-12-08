//! A swap on the interpreter tier: a world of the next version takes over from the
//! running one, as the built tiers' decoders carry their saved state. Each var is
//! carried by the rule they follow ([`patina_link::carry`]), its text copied into
//! the new world's memory, a struct field by field and an enum by its case's name,
//! a map of numbers its rows copied whole; the paused calls go over where the new
//! build has their wait sites ([`World::take_tasks`], M4).

use patina_interp::Val;
use patina_interp::world::World;
use patina_link::carry::{self, Carry, UnitShape};
use patina_link::state::keyed::keyed;
use patina_sema::items::Const;
use patina_sema::{HostPrelude, Ty, UnitSig};

/// Whether a value of `ty` is numbers alone, which its flat values copy whole.
fn plain(ty: Ty) -> bool {
    match ty {
        Ty::Int
        | Ty::Float
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate
        | Ty::Moment
        | Ty::Bool
        | Ty::Enum(_)
        | Ty::Task => true,
        // A stock is in its cell of the ledger, which a swap leaves as it is: the
        // var, or a map's row, holds no more than its place.
        Ty::Conserved(_) => true,
        Ty::Opt(t) => plain(*t),
        Ty::Struct(s) => s.fields.iter().all(|(_, t)| plain(*t)),
        Ty::Payload(p) => p
            .cases
            .iter()
            .all(|(_, fs)| fs.iter().all(|(_, t)| plain(*t))),
        _ => false,
    }
}

/// A var's flat values `vals`, of type `ty` in `old`, as values of `new`: text is
/// copied into its memory.
fn copy(ty: Ty, vals: &[Val], old: &World<'_>, new: &mut World<'_>) -> Result<Vec<Val>, String> {
    let text = |p: Val, n: Val, new: &mut World<'_>| -> Result<[Val; 2], String> {
        let bytes = old
            .m
            .mem
            .read(p.i32() as u32, n.i32() as u32)
            .map_err(|e| format!("a var's text: {e:?}"))?
            .to_vec();
        let at = new
            .put(&bytes)
            .map_err(|e| format!("a var's text: {e:?}"))?;
        Ok([Val::I32(at as i32), n])
    };
    match ty {
        t if plain(t) => Ok(vals.to_vec()),
        Ty::Str | Ty::Text => Ok(text(vals[0], vals[1], new)?.to_vec()),
        Ty::Opt(t) if matches!(*t, Ty::Str | Ty::Text) => {
            let mut out = vec![vals[0]];
            match vals[0].i32() {
                0 => out.extend(&vals[1..]),
                _ => out.extend(text(vals[1], vals[2], new)?),
            }
            Ok(out)
        }
        Ty::Map(kv) if plain(kv.0) && plain(kv.1) => {
            map_rows(patina_ir::lower::map_stride(kv.0, kv.1), vals, old, new)
        }
        other => Err(format!(
            "the interpreter tier carries no var of type `{other}` across a swap"
        )),
    }
}

/// A map whose rows are numbers alone, `vals` its rows and their count in `old`,
/// copied into `new`'s memory after a fresh header ([`patina_ir::maps::HEADER`]):
/// room for these rows, read by no loop, never decoded and with no index.
fn map_rows(
    stride: u32,
    vals: &[Val],
    old: &World<'_>,
    new: &mut World<'_>,
) -> Result<Vec<Val>, String> {
    use patina_ir::maps::{CAP_AT, HEADER};
    let (rows, n) = (vals[0].i32() as u32, vals[1].i32() as u32);
    if rows == 0 {
        return Ok(vals.to_vec());
    }
    let used = old
        .m
        .mem
        .read(rows, stride * n)
        .map_err(|e| format!("a map's rows: {e:?}"))?;
    let mut bytes = vec![0u8; HEADER as usize];
    bytes[CAP_AT as usize..CAP_AT as usize + 4].copy_from_slice(&n.to_le_bytes());
    bytes.extend_from_slice(used);
    let at = new
        .put(&bytes)
        .map_err(|e| format!("a map's rows: {e:?}"))?;
    Ok(vec![Val::I32((at + HEADER as u32) as i32), vals[1]])
}

/// A struct's fields, or an enum case's values: each name and type.
type Fields = [(String, Ty)];

/// A case an enum's flat values hold: its name, the values it carries and their
/// flat values.
type SavedCase<'v> = (String, Vec<(String, Ty)>, &'v [Val]);

/// The two builds' preludes: the old one reads a saved type, the new one a var's.
type Preludes<'p> = (&'p HostPrelude, &'p HostPrelude);

/// A value of `old` type, flat as `vals`, carried as `how` says into `new` type, its
/// parts by name ([`patina_link::carry`]): `start` is the new var's starting flat
/// values, which a part with nothing to carry keeps.
fn carried(
    (old_ty, new_ty): (Ty, Ty),
    how: Carry,
    (vals, start): (&[Val], &[Val]),
    preludes: Preludes<'_>,
    (old, new): (&World<'_>, &mut World<'_>),
) -> Result<Vec<Val>, String> {
    match (how, new_ty) {
        (Carry::Same, t) if keyed(t) => by_name((old_ty, t), (vals, start), preludes, (old, new)),
        (Carry::Same, _) => copy(old_ty, vals, old, new),
        (Carry::IntToFloat, _) => Ok(vec![Val::F64(vals[0].i64() as f64)]),
        (Carry::Optional, Ty::Opt(inner)) => {
            let niche = inner.has_niche();
            let inner_start = if niche { start } else { &start[1..] };
            let v = carried(
                (old_ty, *inner),
                Carry::Same,
                (vals, inner_start),
                preludes,
                (old, new),
            )?;
            Ok(if niche {
                v
            } else {
                std::iter::once(Val::I32(1)).chain(v).collect()
            })
        }
        (Carry::Optional, other) => Err(format!("`{other}` is no optional")),
    }
}

/// A struct or an enum of `old` type into one of `new` type: a struct field by
/// field, an enum by its case's name, as the built tiers' decoders read them.
fn by_name(
    (old_ty, new_ty): (Ty, Ty),
    (vals, start): (&[Val], &[Val]),
    preludes: Preludes<'_>,
    worlds: (&World<'_>, &mut World<'_>),
) -> Result<Vec<Val>, String> {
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
            let Some((case, saved, from)) = saved_case(o, vals, preludes.0) else {
                return Ok(start.to_vec());
            };
            let now = enum_cases(n, preludes.1);
            // By its name, else the case renamed from it (`rain was drizzle`).
            let enum_name = enum_name(n, preludes.1);
            let Some(ci) = now.iter().position(|(c, _)| *c == case).or_else(|| {
                now.iter().position(|(c, _)| {
                    carry::case_was(preludes.1, &enum_name, c).contains(&case)
                })
            }) else {
                return Ok(start.to_vec());
            };
            let mut out = start.to_vec();
            out[0] = Val::I32(ci as i32);
            let to = 1 + now[..ci].iter().map(|(_, fs)| width(fs)).sum::<usize>();
            let fs = &now[ci].1;
            let defaults = match n {
                Ty::Payload(_) => preludes.1.case_defaults(n, ci),
                _ => Vec::new(),
            };
            let got = fields(
                (&saved, fs, &defaults),
                (from, &start[to..to + width(fs)]),
                preludes,
                worlds,
            )?;
            out.splice(to..to + width(fs), got);
            Ok(out)
        }
        // Saved as `none`: `none`; else the value, into a `T` that is there.
        (Ty::Opt(o), Ty::Opt(n)) if n.has_niche() => match vals[0].i32() {
            -1 => Ok(vec![Val::I32(-1)]),
            _ => by_name((*o, *n), (vals, start), preludes, worlds),
        },
        (Ty::Opt(o), Ty::Opt(n)) => {
            let mut out = vec![vals[0]];
            match vals[0].i32() {
                0 => out.extend_from_slice(&start[1..]),
                _ => out.extend(by_name(
                    (*o, *n),
                    (&vals[1..], &start[1..]),
                    preludes,
                    worlds,
                )?),
            }
            Ok(out)
        }
        (o, n) => Err(format!("`{o}` and `{n}` are not carried by name")),
    }
}

/// A struct's (or a case's) fields `old`, flat as `vals`, into the fields `new`,
/// each by its name: a field with nothing to carry starts at its default
/// (`defaults`, by field), else keeps its starting values.
fn fields(
    (old, new, defaults): (&Fields, &Fields, &[Option<Const>]),
    (vals, start): (&[Val], &[Val]),
    preludes: Preludes<'_>,
    (ow, nw): (&World<'_>, &mut World<'_>),
) -> Result<Vec<Val>, String> {
    let mut out = Vec::new();
    let mut at = 0;
    for (i, (name, t)) in new.iter().enumerate() {
        let n = width(&[(name.clone(), *t)]);
        let fresh = match defaults.get(i) {
            Some(Some(c)) => default_vals(*t, c, nw)?,
            _ => start[at..at + n].to_vec(),
        };
        let here = &fresh[..];
        at += n;
        let saved = old.iter().enumerate().find(|(_, (o, _))| o == name);
        let Some((j, (_, ot))) = saved else {
            out.extend_from_slice(here);
            continue;
        };
        let from = width(&old[..j]);
        let was = &vals[from..from + width(&old[j..=j])];
        let text = carry::saved_type(*ot, preludes.0);
        match carry::sources(*t, preludes.1)
            .into_iter()
            .find(|(s, _)| *s == text)
        {
            Some((_, how)) => out.extend(carried(
                (*ot, *t),
                how,
                (was, here),
                preludes,
                (ow, &mut *nw),
            )?),
            None => out.extend_from_slice(here),
        }
    }
    Ok(out)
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
            Cell::List { .. } => return Err("a list default in a struct's field".into()),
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
                (&vals, &start),
                (&oc.prelude, &nc.prelude),
                (old, new),
            )?;
            new.set_var(&u.name, &v.name, &vals);
        }
    }
    Ok(())
}
