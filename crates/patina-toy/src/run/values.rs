//! An event's values between the interpreter tier's flat values and the bytes a
//! paused call wakes with, or the host fires with: the wire format of
//! [`patina_link::generic::Payload`], written in Rust so the tier shares no code
//! with the module's own encoder. It carries what a fired event may carry, and a
//! raise's values of the same types, and the thing a trait's event is raised by (this
//! tier's things are narrow: its handle, its lasting id and its offer).

use patina_interp::world::World;
use patina_interp::{Memory, Val};
use patina_link::generic::Payload;
use patina_sema::Ty;

/// What this tier carries of a value of `ty`, or why not.
fn unsupported(ty: Ty) -> String {
    format!("the interpreter tier carries no event value of type `{ty}`")
}

fn is_float(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::Float
            | Ty::Angle
            | Ty::Time
            | Ty::Distance
            | Ty::Speed
            | Ty::Acceleration
            | Ty::Spin
            | Ty::Rate
    )
}

/// `v` as an unsigned varint, after `out`.
fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// The values `vals` (flat) of types `tys` as wire bytes; text is read from `mem`.
pub fn encode(tys: &[Ty], vals: &[Val], mem: &Memory) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut k = 0;
    for ty in tys {
        // A thing: an entity's (case 0), its handle, its offer, its lasting id.
        if let Ty::Thing(_) = ty {
            for v in [0, vals[k].i64(), vals[k + 2].i64(), vals[k + 1].i64()] {
                put_varint(&mut out, v as u64);
            }
            k += 3;
            continue;
        }
        let p = Payload::new();
        let p = match *ty {
            Ty::Int => p.int(vals[k].i64()),
            t if is_float(t) => p.float(vals[k].f64()),
            Ty::Bool => p.bool(vals[k].i32() != 0),
            Ty::Enum(_) => p.case(vals[k].i32() as u32),
            Ty::Str => {
                let bytes = mem
                    .read(vals[k].i32() as u32, vals[k + 1].i32() as u32)
                    .map_err(|e| format!("an event's text: {e:?}"))?;
                k += 1;
                p.string(&String::from_utf8_lossy(bytes))
            }
            other => return Err(unsupported(other)),
        };
        out.extend(p.into_bytes());
        k += 1;
    }
    Ok(out)
}

/// The wire bytes `bytes` as flat values of types `tys`; text is put in `world`'s
/// heap.
pub fn decode(tys: &[Ty], bytes: &[u8], world: &mut World<'_>) -> Result<Vec<Val>, String> {
    let mut at = 0;
    let short = || "an event's bytes end short".to_string();
    let varint = |at: &mut usize| -> Result<u64, String> {
        let (mut v, mut shift) = (0u64, 0);
        loop {
            let byte = *bytes.get(*at).ok_or_else(short)?;
            *at += 1;
            v |= u64::from(byte & 0x7f) << shift;
            shift += 7;
            if byte & 0x80 == 0 || shift >= 64 {
                return Ok(v);
            }
        }
    };
    let mut out = Vec::new();
    for ty in tys {
        match *ty {
            Ty::Int => {
                let z = varint(&mut at)?;
                out.push(Val::I64(((z >> 1) as i64) ^ -((z & 1) as i64)));
            }
            t if is_float(t) => {
                let b: [u8; 8] = bytes
                    .get(at..at + 8)
                    .and_then(|b| b.try_into().ok())
                    .ok_or_else(short)?;
                at += 8;
                out.push(Val::F64(f64::from_le_bytes(b)));
            }
            Ty::Bool => {
                out.push(Val::I32(i32::from(*bytes.get(at).ok_or_else(short)? != 0)));
                at += 1;
            }
            Ty::Enum(_) => out.push(Val::I32(varint(&mut at)? as i32)),
            // A thing: an entity's, its handle, offer and lasting id; a block cell's,
            // its handle and offer, and no lasting id here.
            Ty::Thing(_) => {
                let case = varint(&mut at)?;
                let (handle, offer) = (varint(&mut at)?, varint(&mut at)?);
                let mut id = 0;
                if case == 0 {
                    id = varint(&mut at)?;
                } else {
                    for _ in 0..5 {
                        varint(&mut at)?;
                    }
                }
                out.extend([handle, id, offer].map(|v| Val::I64(v as i64)));
            }
            Ty::Str => {
                let n = varint(&mut at)? as usize;
                let text = bytes.get(at..at + n).ok_or_else(short)?;
                at += n;
                let p = world
                    .put(text)
                    .map_err(|e| format!("an event's text: {e:?}"))?;
                out.extend([Val::I32(p as i32), Val::I32(n as i32)]);
            }
            other => return Err(unsupported(other)),
        }
    }
    Ok(out)
}
