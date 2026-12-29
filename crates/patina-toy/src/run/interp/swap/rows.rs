//! What a var holds in the world's memory, carried into the next version's world: a
//! value of the same type copied deeply ([`transfer`]: its text, a list's rows and a
//! map's), and a list or a map whose items are carried by their parts' names, item by
//! item ([`carried_rows`]), as the built tiers' decoders read them
//! (`patina_link::state::keyed`). An item with nothing to carry drops out, and so
//! does a map's entry whose enum key an entry kept already holds.

use patina_interp::Val;
use patina_interp::world::World;
use patina_ir::lower::flat;
use patina_ir::{MemTy, ValTy};
use patina_link::carry::{self, Carry};
use patina_sema::Ty;

use super::{Preludes, carried};

/// A value's flat values as a row keeps them: eight bytes each, little-endian, an
/// `i32` in the low four.
pub(super) fn cell_bytes(vals: &[Val]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 * vals.len());
    for v in vals {
        match v {
            Val::I32(n) => {
                out.extend(n.to_le_bytes());
                out.extend([0; 4]);
            }
            Val::I64(n) => out.extend(n.to_le_bytes()),
            Val::F64(x) => out.extend(x.to_le_bytes()),
            Val::F32(x) => {
                out.extend(x.to_le_bytes());
                out.extend([0; 4]);
            }
        }
    }
    out
}

/// The flat values of `ty` in a row of `w`'s memory at `at`.
fn read_cells(w: &World<'_>, at: u32, ty: Ty) -> Result<Vec<Val>, String> {
    flat(ty)
        .into_iter()
        .enumerate()
        .map(|(j, t)| {
            let mt = match t {
                ValTy::I32 => MemTy::I32,
                ValTy::I64 => MemTy::I64,
                _ => MemTy::F64,
            };
            w.m.mem
                .load(mt, at + 8 * j as u32)
                .map_err(|e| format!("a row of a list or a map: {e:?}"))
        })
        .collect()
}

/// Bytes put in `new`'s memory: where they are, 0 for none.
fn put(new: &mut World<'_>, bytes: &[u8]) -> Result<u32, String> {
    if bytes.is_empty() {
        return Ok(0);
    }
    new.put(bytes)
        .map_err(|e| format!("a var's value in the new world: {e:?}"))
}

/// Whether a value of `ty` points into the world's memory anywhere: text, a list, a
/// map, or a struct, an enum's case or an optional holding one. One that doesn't is
/// numbers alone, copied as they are.
fn points(ty: Ty) -> bool {
    match ty {
        Ty::Str | Ty::Text | Ty::List(_) | Ty::Map(_) | Ty::Trait(_) => true,
        Ty::Host(h) => matches!(
            h.repr,
            patina_sema::Repr::Asset | patina_sema::Repr::EntityName
        ),
        Ty::Opt(t) => points(*t),
        Ty::Struct(s) => s.fields.iter().any(|(_, t)| points(*t)),
        Ty::Payload(p) => p
            .cases
            .iter()
            .any(|(_, fs)| fs.iter().any(|(_, t)| points(*t))),
        _ => false,
    }
}

/// A value of type `ty`, flat as `vals` in `old`, as the same value in `new`: its
/// text, a list's rows and a map's copied into `new`'s memory.
pub(super) fn transfer(
    ty: Ty,
    vals: &[Val],
    (old, new): (&World<'_>, &mut World<'_>),
) -> Result<Vec<Val>, String> {
    if !points(ty) {
        return Ok(vals.to_vec());
    }
    match ty {
        Ty::Str | Ty::Text => {
            let bytes = old
                .m
                .mem
                .read(vals[0].i32() as u32, vals[1].i32() as u32)
                .map_err(|e| format!("a var's text: {e:?}"))?
                .to_vec();
            let at = new
                .put(&bytes)
                .map_err(|e| format!("a var's text: {e:?}"))?;
            Ok(vec![Val::I32(at as i32), vals[1]])
        }
        Ty::Opt(t) if t.has_niche() => transfer(*t, vals, (old, new)),
        Ty::Opt(t) => match vals[0].i32() {
            0 => Ok(vals.to_vec()),
            _ => Ok(std::iter::once(vals[0])
                .chain(transfer(*t, &vals[1..], (old, new))?)
                .collect()),
        },
        Ty::Struct(s) => {
            let mut out = Vec::with_capacity(vals.len());
            let mut at = 0;
            for (_, t) in &s.fields {
                let n = flat(*t).len();
                out.extend(transfer(*t, &vals[at..at + n], (old, new))?);
                at += n;
            }
            Ok(out)
        }
        Ty::Payload(p) => {
            let mut out = vals.to_vec();
            let ci = vals[0].i32();
            let mut at = 1;
            for (i, (_, fs)) in p.cases.iter().enumerate() {
                for (_, t) in fs {
                    let n = flat(*t).len();
                    if i as i32 == ci {
                        let v = transfer(*t, &vals[at..at + n], (old, new))?;
                        out.splice(at..at + n, v);
                    }
                    at += n;
                }
            }
            Ok(out)
        }
        Ty::List(item) => {
            let stride = patina_ir::lower::list_stride(*item);
            let (rows, n) = (vals[0].i32() as u32, vals[1].i32() as u32);
            let mut bytes = Vec::new();
            for i in 0..n {
                let one = read_cells(old, rows + i * stride, *item)?;
                let mut row = transfer(*item, &one, (old, new))?;
                row.resize(stride as usize / 8, Val::I32(0));
                bytes.extend(cell_bytes(&row));
            }
            Ok(vec![Val::I32(put(new, &bytes)? as i32), vals[1]])
        }
        Ty::Map(kv) => {
            let (rows, n) = (vals[0].i32() as u32, vals[1].i32() as u32);
            let mut kept = Vec::new();
            for i in 0..n {
                let at = rows + i * patina_ir::lower::map_stride(kv.0, kv.1);
                let key = read_cells(old, at, kv.0)?;
                let value = read_cells(old, at + patina_ir::lower::key_width(kv.0), kv.1)?;
                kept.push((
                    transfer(kv.0, &key, (old, new))?,
                    transfer(kv.1, &value, (old, new))?,
                ));
            }
            map_rows(&kept, new)
        }
        other => Err(format!(
            "the interpreter tier carries no var of type `{other}` across a swap"
        )),
    }
}

/// A map's entries, each its key's and its value's flat values, put in `new`'s
/// memory after a fresh header ([`patina_ir::maps::HEADER`]): room for these rows,
/// read by no loop, never decoded and with no index. A map of none is no rows.
fn map_rows(entries: &[(Vec<Val>, Vec<Val>)], new: &mut World<'_>) -> Result<Vec<Val>, String> {
    use patina_ir::maps::{CAP_AT, HEADER};
    if entries.is_empty() {
        return Ok(vec![Val::I32(0), Val::I32(0)]);
    }
    let n = entries.len() as u32;
    let mut bytes = vec![0u8; HEADER as usize];
    bytes[CAP_AT as usize..CAP_AT as usize + 4].copy_from_slice(&n.to_le_bytes());
    for (k, v) in entries {
        bytes.extend(cell_bytes(k));
        bytes.extend(cell_bytes(v));
    }
    let at = put(new, &bytes)?;
    Ok(vec![
        Val::I32((at + HEADER as u32) as i32),
        Val::I32(n as i32),
    ])
}

/// A list or a map of `old` type, its rows and their count `vals` in `old`, carried
/// into `new` type item by item: each item (each entry's key and value) by its parts'
/// names, or copied when it is a plain value; an item that can't be carried drops
/// out, and so does an entry whose enum key a kept entry holds already.
pub(super) fn carried_rows(
    (old_ty, new_ty): (Ty, Ty),
    vals: &[Val],
    preludes: Preludes<'_>,
    (old, new): (&World<'_>, &mut World<'_>),
) -> Result<Vec<Val>, String> {
    let (rows, n) = (vals[0].i32() as u32, vals[1].i32() as u32);
    match (old_ty, new_ty) {
        (Ty::List(o), Ty::List(t)) => {
            let stride = patina_ir::lower::list_stride(*t);
            let (mut bytes, mut kept) = (Vec::new(), 0);
            for i in 0..n {
                let one = read_cells(old, rows + i * patina_ir::lower::list_stride(*o), *o)?;
                if let Some(mut row) = part((*o, *t), &one, preludes, (old, new))? {
                    row.resize(stride as usize / 8, Val::I32(0));
                    bytes.extend(cell_bytes(&row));
                    kept += 1;
                }
            }
            Ok(vec![Val::I32(put(new, &bytes)? as i32), Val::I32(kept)])
        }
        (Ty::Map(o), Ty::Map(t)) => {
            let mut kept: Vec<(Vec<Val>, Vec<Val>)> = Vec::new();
            for i in 0..n {
                let at = rows + i * patina_ir::lower::map_stride(o.0, o.1);
                let key = read_cells(old, at, o.0)?;
                let value = read_cells(old, at + patina_ir::lower::key_width(o.0), o.1)?;
                let Some(key) = part((o.0, t.0), &key, preludes, (old, new))? else {
                    continue;
                };
                let Some(value) = part((o.1, t.1), &value, preludes, (old, new))? else {
                    continue;
                };
                // Two old cases renamed into one keep the first entry.
                if matches!(t.0, Ty::Enum(_))
                    && kept.iter().any(|(k, _)| k[0].i32() == key[0].i32())
                {
                    continue;
                }
                kept.push((key, value));
            }
            map_rows(&kept, new)
        }
        (o, t) => Err(format!("`{o}` and `{t}` have no rows to carry")),
    }
}

/// One item (or one entry's key or value) of `old` type, flat as `vals`, as one of
/// `new` type: by its parts' names with no starting value, so a part with nothing to
/// carry and no default loses it (none back); a plain value copied.
pub(super) fn part(
    (old_ty, new_ty): (Ty, Ty),
    vals: &[Val],
    preludes: Preludes<'_>,
    worlds: (&World<'_>, &mut World<'_>),
) -> Result<Option<Vec<Val>>, String> {
    let text = carry::saved_type(old_ty, preludes.0);
    let how = carry::sources(new_ty, preludes.1)
        .into_iter()
        .find(|(s, _)| *s == text)
        .map_or(Carry::Same, |(_, how)| how);
    carried((old_ty, new_ty), how, (vals, None), preludes, worlds)
}
