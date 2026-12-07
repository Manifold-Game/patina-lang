//! A swap on the interpreter tier: a world of the next version takes over from the
//! running one, as the built tiers' decoders carry their saved state. Each var is
//! carried by the rule they follow ([`patina_link::carry`]), its text copied into
//! the new world's memory; the paused calls go over where the new build has their
//! wait sites ([`World::take_tasks`], M4).

use patina_interp::Val;
use patina_interp::world::World;
use patina_link::carry::{Carry, UnitShape};
use patina_sema::{Ty, UnitSig};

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
        other => Err(format!(
            "the interpreter tier carries no var of type `{other}` across a swap"
        )),
    }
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
            let Some((_, how)) = shape.takes.iter().find(|(t, _)| *t == saved.ty) else {
                continue;
            };
            let Some(old_ty) = ou.vars.iter().find(|o| o.name == saved.name).map(|o| o.ty) else {
                continue;
            };
            let vals = old.var(&ou.name, &saved.name);
            let vals = match how {
                Carry::Same => copy(old_ty, &vals, old, new)?,
                Carry::IntToFloat => vec![Val::F64(vals[0].i64() as f64)],
                Carry::Optional => {
                    let inner = copy(old_ty, &vals, old, new)?;
                    match v.ty {
                        Ty::Opt(t) if t.has_niche() => inner,
                        _ => std::iter::once(Val::I32(1)).chain(inner).collect(),
                    }
                }
            };
            new.set_var(&u.name, &v.name, &vals);
        }
    }
    Ok(())
}
