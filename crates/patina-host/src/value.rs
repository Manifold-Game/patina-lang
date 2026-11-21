//! Schema-driven postcard values: build a payload as a tree of [`Value`]s and encode
//! it against its schema, or decode bytes back into a tree. The compiler encodes
//! constant payloads with this at compile time (a mod's declarations, a fixed message);
//! tests decode what generated code wrote.
//!
//! Postcard is positional: structs and tuples are their fields in order, enums a varint
//! discriminant then the variant's payload, options a 0/1 byte, sequences a varint
//! length, unsigned integers above `u8` varints, signed ones zigzag varints, floats
//! little-endian. A struct value may leave fields out: they encode as the field type's
//! default (zero, false, empty, `None`, an enum's first variant with defaults).

use crate::schema::{Payload, Prim, Schemas, Ty, TypeDef};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Uint(u64),
    /// A `u128` past what a `u64` holds (a handler mask's entity kinds past 32).
    Uint128(u128),
    Int(i64),
    F32(f32),
    F64(f64),
    Bool(bool),
    Str(String),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Option(Option<Box<Value>>),
    Tuple(Vec<Value>),
    /// Fields by name; missing fields take their defaults.
    Struct(Vec<(String, Value)>),
    /// An enum variant: its name and its payload (`None` for a unit variant; a
    /// `Tuple` or `Struct` for the others, or the single value of a one-field tuple).
    Variant(String, Option<Box<Value>>),
}

impl Value {
    pub fn record(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
        Value::Struct(
            fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        )
    }
    pub fn unit(name: &str) -> Value {
        Value::Variant(name.to_string(), None)
    }
    pub fn variant(name: &str, payload: Value) -> Value {
        Value::Variant(name.to_string(), Some(Box::new(payload)))
    }
    pub fn str(s: impl Into<String>) -> Value {
        Value::Str(s.into())
    }
    pub fn some(v: Value) -> Value {
        Value::Option(Some(Box::new(v)))
    }
    pub fn none() -> Value {
        Value::Option(None)
    }
    pub fn list(items: impl IntoIterator<Item = Value>) -> Value {
        Value::List(items.into_iter().collect())
    }

    pub fn field(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Struct(fields) => fields.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
    }
}

/// [`write_varint`] of a `u128`: postcard's varint, as wide as it needs.
pub fn write_varint128(mut v: u128, out: &mut Vec<u8>) {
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

pub fn write_varint(mut v: u64, out: &mut Vec<u8>) {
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

pub fn zigzag(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

fn unzigzag(v: u64) -> i64 {
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

/// Encode `value` as `ty`.
pub fn encode(schemas: &Schemas, ty: &Ty, value: &Value) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    Encoder { schemas }.ty(ty, Some(value), &mut out, "")?;
    Ok(out)
}

/// Encode payload `name` (a key of the contract's `payloads.schemas`).
pub fn encode_payload(schemas: &Schemas, name: &str, value: &Value) -> Result<Vec<u8>, String> {
    let def = schemas
        .payloads
        .get(name)
        .ok_or_else(|| format!("the host contract has no payload `{name}`"))?;
    encode(schemas, &def.shape, value)
}

struct Encoder<'s> {
    schemas: &'s Schemas,
}

impl Encoder<'_> {
    fn ty(&self, ty: &Ty, v: Option<&Value>, out: &mut Vec<u8>, path: &str) -> Result<(), String> {
        let bad = |what: &str| format!("{path}: expected {what}, got {v:?}");
        match ty {
            Ty::Prim(p) => match (p, v) {
                (Prim::U8, None) | (Prim::I8, None) | (Prim::Bool, None) => out.push(0),
                (Prim::U8, Some(Value::Uint(n))) => out.push(*n as u8),
                (Prim::I8, Some(Value::Int(n))) => out.push(*n as i8 as u8),
                (Prim::Bool, Some(Value::Bool(b))) => out.push(u8::from(*b)),
                (Prim::U16 | Prim::U32 | Prim::U64, None) => out.push(0),
                (Prim::U16 | Prim::U32 | Prim::U64 | Prim::U128, Some(Value::Uint(n))) => {
                    write_varint(*n, out)
                }
                (Prim::U128, None) => out.push(0),
                (Prim::U128, Some(Value::Uint128(n))) => write_varint128(*n, out),
                (Prim::I16 | Prim::I32 | Prim::I64, None) => out.push(0),
                (Prim::I16 | Prim::I32 | Prim::I64, Some(Value::Int(n))) => {
                    write_varint(zigzag(*n), out)
                }
                (Prim::F32, None) => out.extend_from_slice(&0f32.to_le_bytes()),
                (Prim::F32, Some(Value::F32(f))) => out.extend_from_slice(&f.to_le_bytes()),
                (Prim::F64, None) => out.extend_from_slice(&0f64.to_le_bytes()),
                (Prim::F64, Some(Value::F64(f))) => out.extend_from_slice(&f.to_le_bytes()),
                (Prim::String, None) | (Prim::Bytes, None) => out.push(0),
                (Prim::String, Some(Value::Str(s))) => {
                    write_varint(s.len() as u64, out);
                    out.extend_from_slice(s.as_bytes());
                }
                (Prim::Bytes, Some(Value::Bytes(b))) => {
                    write_varint(b.len() as u64, out);
                    out.extend_from_slice(b);
                }
                _ => return Err(bad(&format!("{p:?}"))),
            },
            Ty::List(elem) => match v {
                None => out.push(0),
                Some(Value::List(items)) => {
                    write_varint(items.len() as u64, out);
                    for (i, item) in items.iter().enumerate() {
                        self.ty(elem, Some(item), out, &format!("{path}[{i}]"))?;
                    }
                }
                Some(Value::Bytes(b)) if **elem == Ty::Prim(Prim::U8) => {
                    write_varint(b.len() as u64, out);
                    out.extend_from_slice(b);
                }
                _ => return Err(bad("a list")),
            },
            Ty::Map(k, val) => match v {
                None => out.push(0),
                Some(Value::Map(entries)) => {
                    write_varint(entries.len() as u64, out);
                    for (key, value) in entries {
                        self.ty(k, Some(key), out, path)?;
                        self.ty(val, Some(value), out, path)?;
                    }
                }
                _ => return Err(bad("a map")),
            },
            Ty::Option(inner) => match v {
                None | Some(Value::Option(None)) => out.push(0),
                Some(Value::Option(Some(x))) => {
                    out.push(1);
                    self.ty(inner, Some(x), out, path)?;
                }
                _ => return Err(bad("an option")),
            },
            Ty::Tuple(items) => match v {
                None => {
                    for t in items {
                        self.ty(t, None, out, path)?;
                    }
                }
                Some(Value::Tuple(vals)) if vals.len() == items.len() => {
                    for (i, (t, x)) in items.iter().zip(vals).enumerate() {
                        self.ty(t, Some(x), out, &format!("{path}.{i}"))?;
                    }
                }
                _ => return Err(bad("a tuple")),
            },
            Ty::Array(elem, len) => match v {
                None => {
                    for _ in 0..*len {
                        self.ty(elem, None, out, path)?;
                    }
                }
                Some(Value::List(items)) if items.len() == *len => {
                    for item in items {
                        self.ty(elem, Some(item), out, path)?;
                    }
                }
                Some(Value::Bytes(b)) if b.len() == *len && **elem == Ty::Prim(Prim::U8) => {
                    out.extend_from_slice(b)
                }
                _ => return Err(bad(&format!("{len} items"))),
            },
            Ty::Ref(name) => self.named(name, v, out, path)?,
        }
        Ok(())
    }

    fn named(
        &self,
        name: &str,
        v: Option<&Value>,
        out: &mut Vec<u8>,
        path: &str,
    ) -> Result<(), String> {
        let path = if path.is_empty() {
            name.to_string()
        } else {
            path.to_string()
        };
        match self.schemas.get(name)? {
            TypeDef::Struct(fields) => {
                let given = match v {
                    None => &[][..],
                    Some(Value::Struct(f)) => f.as_slice(),
                    _ => return Err(format!("{path}: expected a `{name}` record, got {v:?}")),
                };
                for (fname, _) in given {
                    if !fields.iter().any(|f| &f.name == fname) {
                        return Err(format!("{path}: `{name}` has no field `{fname}`"));
                    }
                }
                for f in fields {
                    let fv = given.iter().find(|(n, _)| n == &f.name).map(|(_, v)| v);
                    self.ty(&f.ty, fv, out, &format!("{path}.{}", f.name))?;
                }
            }
            TypeDef::TupleStruct(items) => match v {
                None => {
                    for t in items {
                        self.ty(t, None, out, &path)?;
                    }
                }
                Some(Value::Tuple(vals)) => {
                    for (t, x) in items.iter().zip(vals) {
                        self.ty(t, Some(x), out, &path)?;
                    }
                }
                Some(single) if items.len() == 1 => self.ty(&items[0], Some(single), out, &path)?,
                _ => return Err(format!("{path}: expected `{name}`")),
            },
            TypeDef::Enum(variants) => {
                let (variant, payload) = match v {
                    None => (variants.first().ok_or("an empty enum")?, None),
                    Some(Value::Variant(vname, payload)) => (
                        variants
                            .iter()
                            .find(|x| &x.name == vname)
                            .ok_or_else(|| format!("{path}: `{name}` has no variant `{vname}`"))?,
                        payload.as_deref(),
                    ),
                    _ => return Err(format!("{path}: expected a `{name}` variant, got {v:?}")),
                };
                write_varint(u64::from(variant.index), out);
                let vpath = format!("{path}::{}", variant.name);
                match &variant.payload {
                    Payload::Unit => {}
                    Payload::Tuple(items) => match payload {
                        None => {
                            for t in items {
                                self.ty(t, None, out, &vpath)?;
                            }
                        }
                        Some(Value::Tuple(vals))
                            if vals.len() == items.len() && items.len() != 1 =>
                        {
                            for (t, x) in items.iter().zip(vals) {
                                self.ty(t, Some(x), out, &vpath)?;
                            }
                        }
                        Some(single) if items.len() == 1 => {
                            self.ty(&items[0], Some(single), out, &vpath)?
                        }
                        _ => return Err(format!("{vpath}: payload does not fit")),
                    },
                    Payload::Struct(fields) => {
                        let given = match payload {
                            None => &[][..],
                            Some(Value::Struct(f)) => f.as_slice(),
                            _ => return Err(format!("{vpath}: expected fields")),
                        };
                        // As for a struct: a name the variant lacks is a mistake,
                        // never a field left at its default.
                        for (fname, _) in given {
                            if !fields.iter().any(|f| &f.name == fname) {
                                return Err(format!("{vpath}: no field `{fname}`"));
                            }
                        }
                        for f in fields {
                            let fv = given.iter().find(|(n, _)| n == &f.name).map(|(_, v)| v);
                            self.ty(&f.ty, fv, out, &format!("{vpath}.{}", f.name))?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// Decode `bytes` as `ty`; every byte must be used.
pub fn decode(schemas: &Schemas, ty: &Ty, bytes: &[u8]) -> Result<Value, String> {
    let mut d = Decoder {
        schemas,
        bytes,
        pos: 0,
    };
    let v = d.ty(ty)?;
    if d.pos != bytes.len() {
        return Err(format!("{} bytes left over", bytes.len() - d.pos));
    }
    Ok(v)
}

struct Decoder<'s, 'b> {
    schemas: &'s Schemas,
    bytes: &'b [u8],
    pos: usize,
}

impl Decoder<'_, '_> {
    fn byte(&mut self) -> Result<u8, String> {
        let b = *self.bytes.get(self.pos).ok_or("truncated")?;
        self.pos += 1;
        Ok(b)
    }
    fn varint128(&mut self) -> Result<u128, String> {
        let mut out = 0u128;
        let mut shift = 0;
        loop {
            let b = self.byte()?;
            out |= u128::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Ok(out);
            }
            shift += 7;
            if shift > 127 {
                return Err("an overlong varint".into());
            }
        }
    }

    fn varint(&mut self) -> Result<u64, String> {
        let mut out = 0u64;
        let mut shift = 0;
        loop {
            let b = self.byte()?;
            out |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Ok(out);
            }
            shift += 7;
            if shift > 63 {
                return Err("an overlong varint".into());
            }
        }
    }
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let s = self.bytes.get(self.pos..self.pos + n).ok_or("truncated")?;
        self.pos += n;
        Ok(s)
    }
    fn ty(&mut self, ty: &Ty) -> Result<Value, String> {
        Ok(match ty {
            Ty::Prim(p) => match p {
                Prim::U8 => Value::Uint(u64::from(self.byte()?)),
                Prim::I8 => Value::Int(i64::from(self.byte()? as i8)),
                Prim::Bool => Value::Bool(self.byte()? != 0),
                Prim::U16 | Prim::U32 | Prim::U64 => Value::Uint(self.varint()?),
                Prim::U128 => {
                    let v = self.varint128()?;
                    match u64::try_from(v) {
                        Ok(n) => Value::Uint(n),
                        Err(_) => Value::Uint128(v),
                    }
                }
                Prim::I16 | Prim::I32 | Prim::I64 => Value::Int(unzigzag(self.varint()?)),
                Prim::F32 => Value::F32(f32::from_le_bytes(self.take(4)?.try_into().unwrap())),
                Prim::F64 => Value::F64(f64::from_le_bytes(self.take(8)?.try_into().unwrap())),
                Prim::String => {
                    let n = self.varint()? as usize;
                    Value::Str(
                        String::from_utf8(self.take(n)?.to_vec()).map_err(|e| e.to_string())?,
                    )
                }
                Prim::Bytes => {
                    let n = self.varint()? as usize;
                    Value::Bytes(self.take(n)?.to_vec())
                }
            },
            Ty::List(elem) => {
                let n = self.varint()? as usize;
                let mut items = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    items.push(self.ty(elem)?);
                }
                Value::List(items)
            }
            Ty::Map(k, v) => {
                let n = self.varint()? as usize;
                let mut items = Vec::new();
                for _ in 0..n {
                    items.push((self.ty(k)?, self.ty(v)?));
                }
                Value::Map(items)
            }
            Ty::Option(inner) => match self.byte()? {
                0 => Value::Option(None),
                1 => Value::Option(Some(Box::new(self.ty(inner)?))),
                b => return Err(format!("an option tag {b}")),
            },
            Ty::Tuple(items) => {
                Value::Tuple(items.iter().map(|t| self.ty(t)).collect::<Result<_, _>>()?)
            }
            Ty::Array(elem, len) => {
                Value::List((0..*len).map(|_| self.ty(elem)).collect::<Result<_, _>>()?)
            }
            Ty::Ref(name) => match self.schemas.get(name)?.clone() {
                TypeDef::Struct(fields) => Value::Struct(
                    fields
                        .iter()
                        .map(|f| Ok((f.name.clone(), self.ty(&f.ty)?)))
                        .collect::<Result<_, String>>()?,
                ),
                TypeDef::TupleStruct(items) => {
                    Value::Tuple(items.iter().map(|t| self.ty(t)).collect::<Result<_, _>>()?)
                }
                TypeDef::Enum(variants) => {
                    let ix = self.varint()? as u32;
                    let v = variants
                        .iter()
                        .find(|v| v.index == ix)
                        .ok_or_else(|| format!("`{name}` has no variant {ix}"))?;
                    let payload = match &v.payload {
                        Payload::Unit => None,
                        Payload::Tuple(items) if items.len() == 1 => {
                            Some(Box::new(self.ty(&items[0])?))
                        }
                        Payload::Tuple(items) => Some(Box::new(Value::Tuple(
                            items.iter().map(|t| self.ty(t)).collect::<Result<_, _>>()?,
                        ))),
                        Payload::Struct(fields) => Some(Box::new(Value::Struct(
                            fields
                                .iter()
                                .map(|f| Ok((f.name.clone(), self.ty(&f.ty)?)))
                                .collect::<Result<_, String>>()?,
                        ))),
                    };
                    Value::Variant(v.name.clone(), payload)
                }
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{Field, Variant};

    fn schemas() -> Schemas {
        let mut s = Schemas::default();
        s.types.insert(
            "Ref".into(),
            TypeDef::Struct(vec![
                Field {
                    name: "entity".into(),
                    ty: Ty::Prim(Prim::U64),
                },
                Field {
                    name: "id".into(),
                    ty: Ty::Prim(Prim::U64),
                },
            ]),
        );
        s.types.insert(
            "Ev".into(),
            TypeDef::Enum(vec![
                Variant {
                    name: "None".into(),
                    index: 0,
                    payload: Payload::Unit,
                },
                Variant {
                    name: "Hit".into(),
                    index: 9,
                    payload: Payload::Struct(vec![
                        Field {
                            name: "target".into(),
                            ty: Ty::Ref("Ref".into()),
                        },
                        Field {
                            name: "n".into(),
                            ty: Ty::Prim(Prim::I64),
                        },
                        Field {
                            name: "peer".into(),
                            ty: Ty::Option(Box::new(Ty::Prim(Prim::U64))),
                        },
                    ]),
                },
            ]),
        );
        s
    }

    #[test]
    fn round_trip_with_defaults() {
        let s = schemas();
        let v = Value::variant(
            "Hit",
            Value::record([
                ("target", Value::record([("entity", Value::Uint(300))])),
                ("n", Value::Int(-2)),
            ]),
        );
        let bytes = encode(&s, &Ty::Ref("Ev".into()), &v).unwrap();
        // 9, target {300 = ac 02, id 0}, n -2 = zigzag 3, peer none.
        assert_eq!(bytes, vec![9, 0xac, 0x02, 0, 3, 0]);
        let back = decode(&s, &Ty::Ref("Ev".into()), &bytes).unwrap();
        assert_eq!(back.field("x"), None);
        let Value::Variant(name, Some(payload)) = back else {
            panic!()
        };
        assert_eq!(name, "Hit");
        assert_eq!(payload.field("n"), Some(&Value::Int(-2)));
    }

    #[test]
    fn unknown_fields_are_refused() {
        let s = schemas();
        let v = Value::record([("entity", Value::Uint(1)), ("wrong", Value::Uint(2))]);
        assert!(
            encode(&s, &Ty::Ref("Ref".into()), &v)
                .unwrap_err()
                .contains("no field")
        );
    }
}
