//! Analytics events, over the engine's `manifold:core/analytics` [TIER-2 A4]:
//! `analytics.emit("wave.end", wave: 3, won: true)`.
//!
//! The checker turns each call into one string saying the event's name and each
//! field's key and kind (`wave.end,i:wave,b:won`), then the field values; the glue
//! is one function for each such string, named after it ([`EMIT`] then the string),
//! taking the values. It writes the engine's `list<field>` (each key from the module's
//! data, each value in its case) and calls `emit`. Events are best effort: a refusal
//! (the name or a key past what the engine allows, a decimal that is not finite, a
//! text too long) drops the event and the run goes on.

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::{Function, Module, Operand, ValTy};
use patina_ir::{Inst, MemTy};

use crate::glue::Glue;

/// The start of each emit's glue's name; the rest is the call's string.
pub const EMIT: &str = "patina.analytics.emit/";

/// One field of an event: its key and the kind of its value (`b`, `i`, `f` or `s`).
struct Field<'a> {
    key: &'a str,
    kind: char,
}

/// The event's name and fields from the checker's string.
fn parse(desc: &str) -> Result<(&str, Vec<Field<'_>>), String> {
    let mut parts = desc.split(',');
    let name = parts.next().unwrap_or_default();
    let fields = parts
        .map(|p| {
            let (kind, key) = p
                .split_once(':')
                .ok_or_else(|| format!("analytics field `{p}` names no kind"))?;
            let kind = kind
                .chars()
                .next()
                .filter(|c| matches!(c, 'b' | 'i' | 'f' | 's'))
                .ok_or_else(|| format!("analytics field `{p}`: unknown kind"))?;
            Ok(Field { key, kind })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok((name, fields))
}

/// The flat values a field of `kind` is passed as.
fn flat(kind: char) -> Vec<ValTy> {
    match kind {
        'b' => vec![ValTy::I32],
        'i' => vec![ValTy::I64],
        'f' => vec![ValTy::F64],
        _ => vec![ValTy::I32, ValTy::I32],
    }
}

impl Glue<'_> {
    /// [`EMIT`] for the call string `desc`.
    pub(crate) fn emit_fn(&self, m: &mut Module, desc: &str) -> Result<Function, String> {
        let (name, fields) = parse(desc)?;
        let iface = self.iface("manifold:core/analytics");
        let (emit, sig) = self.import(m, &iface, "emit")?;
        let ret = self.types.result_of(&iface, "emit")?;
        let list = self.types.param_of(&iface, "emit", "fields")?;
        let field = self.types.list_element(&list)?;
        let (key_at, _) = self.types.field(&field, "key")?;
        let (value_at, value) = self.types.field(&field, "value")?;
        let payload = self.types.variant_payload(&value)?;
        let stride = self.types.size(&field);
        let case = |c: &str| self.types.case(&value, c).map(|k| k as i32);
        let cases = [
            ('b', case("boolean")?),
            ('i', case("integer")?),
            ('f', case("decimal")?),
            ('s', case("text")?),
        ];
        let params: Vec<ValTy> = fields.iter().flat_map(|f| flat(f.kind)).collect();
        let mut b = FnBuilder::new(format!("{EMIT}{desc}"), params, vec![]);
        let rows = Self::alloc(&mut b, (stride * fields.len() as u32).max(8), 8);
        let mut k = 0;
        for (i, f) in fields.iter().enumerate() {
            let row = i as u32 * stride;
            let key = Operand::Data(m.data(f.key.as_bytes().to_vec()));
            b.store(MemTy::I32, l(rows), row + key_at, key);
            b.store(
                MemTy::I32,
                l(rows),
                row + key_at + 4,
                i32c(f.key.len() as i32),
            );
            let tag = cases.iter().find(|(c, _)| *c == f.kind).map(|(_, t)| *t);
            let at = row + value_at;
            b.store(MemTy::U8, l(rows), at, i32c(tag.unwrap_or(0)));
            let p = at + payload;
            match f.kind {
                'b' => b.store(MemTy::U8, l(rows), p, l(b.param(k))),
                'i' => b.store(MemTy::I64, l(rows), p, l(b.param(k))),
                'f' => b.store(MemTy::F64, l(rows), p, l(b.param(k))),
                _ => {
                    b.store(MemTy::I32, l(rows), p, l(b.param(k)));
                    b.store(MemTy::I32, l(rows), p + 4, l(b.param(k + 1)));
                }
            }
            k += flat(f.kind).len();
        }
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let named = Operand::Data(m.data(name.as_bytes().to_vec()));
        let args = vec![
            named,
            i32c(name.len() as i32),
            l(rows),
            i32c(fields.len() as i32),
            l(rp),
        ];
        // Read only to drop: a refusal is not the run's to fail on.
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: emit,
            args,
            results: vec![],
        });
        // Best effort: a refused event is dropped.
        b.ret(vec![]);
        Ok(b.finish())
    }
}
