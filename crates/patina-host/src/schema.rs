//! Payload schemas: the shape of every postcard payload the host exchanges with guests,
//! read from the engine contract's `payloads` (`contract.json`). Codecs are generated
//! from these, so a new engine event or declaration field needs no compiler change.

use std::collections::BTreeMap;

use serde_json::Value as Json;

/// A primitive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Prim {
    U8,
    U16,
    U32,
    U64,
    /// A wider handler mask (the engine's `HandlerDecl.kinds` since base-lib-4's
    /// E16): a varint, as the narrower ones are.
    U128,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    Bool,
    String,
    /// A byte string (`serde_bytes`): the same wire form as a list of `u8`.
    Bytes,
}

impl Prim {
    fn parse(name: &str) -> Option<Prim> {
        Some(match name {
            "u8" => Prim::U8,
            "u16" => Prim::U16,
            "u32" => Prim::U32,
            "u64" => Prim::U64,
            "u128" => Prim::U128,
            "i8" => Prim::I8,
            "i16" => Prim::I16,
            "i32" => Prim::I32,
            "i64" => Prim::I64,
            "f32" => Prim::F32,
            "f64" => Prim::F64,
            "bool" => Prim::Bool,
            "string" => Prim::String,
            "bytes" => Prim::Bytes,
            _ => return None,
        })
    }
}

/// A type as a field or payload names it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    Prim(Prim),
    List(Box<Ty>),
    Option(Box<Ty>),
    Tuple(Vec<Ty>),
    Array(Box<Ty>, usize),
    Map(Box<Ty>, Box<Ty>),
    /// A named type in [`Schemas::types`].
    Ref(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub ty: Ty,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Payload {
    Unit,
    Tuple(Vec<Ty>),
    Struct(Vec<Field>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    pub name: String,
    /// The wire discriminant (the schema pins it; a later variant never renumbers).
    pub index: u32,
    pub payload: Payload,
}

/// A named type's definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeDef {
    Struct(Vec<Field>),
    TupleStruct(Vec<Ty>),
    Enum(Vec<Variant>),
}

/// A payload's root and how it is versioned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PayloadDef {
    pub shape: Ty,
    /// For an envelope payload, the version this engine writes and reads directly
    /// (its leading `format_version`).
    pub envelope: Option<u16>,
    /// For a `track` payload, its shape's hash in this contract (`pay1:` and 32 hex
    /// digits): what a mod that encodes or decodes it claims in its declarations, so
    /// that an engine whose shape differs refuses the mod at load instead of
    /// misreading its bytes (declarations v16, the engine's D07). None for an
    /// envelope payload, which says its own version, and from a contract before
    /// payload hashes.
    pub hash: Option<String>,
    /// Where its bytes cross: the functions, as `manifold:core/tasks.start#spawn`
    /// (the interface, its function, and the parameter or `result`).
    pub sites: Vec<String>,
}

impl PayloadDef {
    /// The interface (unversioned, `manifold:core/tasks`) and function (`start`) of
    /// each place its bytes cross.
    pub fn site_functions(&self) -> impl Iterator<Item = (&str, &str)> {
        self.sites.iter().filter_map(|site| {
            let site = site.split('#').next()?;
            // The function follows the first `.` after the interface's last `/`
            // (a method's name, `[method]handle.read`, has a `.` of its own).
            let slash = site.rfind('/')?;
            let dot = slash + site[slash..].find('.')?;
            Some((&site[..dot], &site[dot + 1..]))
        })
    }
}

/// Every payload type of one host contract.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schemas {
    pub types: BTreeMap<String, TypeDef>,
    pub payloads: BTreeMap<String, PayloadDef>,
}

fn parse_ty(j: &Json) -> Result<Ty, String> {
    if let Some(name) = j.as_str() {
        return Prim::parse(name)
            .map(Ty::Prim)
            .ok_or_else(|| format!("unknown primitive `{name}`"));
    }
    let obj = j.as_object().ok_or("a type is a name or an object")?;
    let (k, v) = obj.iter().next().ok_or("an empty type")?;
    Ok(match k.as_str() {
        "ref" => Ty::Ref(v.as_str().ok_or("ref names a type")?.to_string()),
        "list" => Ty::List(Box::new(parse_ty(v)?)),
        "option" => Ty::Option(Box::new(parse_ty(v)?)),
        "tuple" => Ty::Tuple(
            v.as_array()
                .ok_or("tuple lists types")?
                .iter()
                .map(parse_ty)
                .collect::<Result<_, _>>()?,
        ),
        "array" => Ty::Array(
            Box::new(parse_ty(&v["element"])?),
            v["len"].as_u64().ok_or("array len")? as usize,
        ),
        "map" => Ty::Map(
            Box::new(parse_ty(&v["key"])?),
            Box::new(parse_ty(&v["value"])?),
        ),
        other => return Err(format!("unknown type shape `{other}`")),
    })
}

fn parse_fields(j: &Json) -> Result<Vec<Field>, String> {
    j.as_array()
        .map(|a| a.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|f| {
            Ok(Field {
                name: f["name"].as_str().ok_or("a field has a name")?.to_string(),
                ty: parse_ty(&f["type"])?,
            })
        })
        .collect()
}

impl Schemas {
    /// Read the `payloads` object of a contract (`contract.json`).
    pub fn from_contract(contract: &Json) -> Result<Self, String> {
        let payloads = &contract["payloads"];
        let mut out = Schemas::default();
        for (name, def) in payloads["types"].as_object().ok_or("payloads.types")? {
            let kind = def["kind"].as_str().unwrap_or("");
            let parsed = match kind {
                "struct" => TypeDef::Struct(parse_fields(&def["fields"])?),
                "tuple-struct" => TypeDef::TupleStruct(
                    def["fields"]
                        .as_array()
                        .map(|a| a.as_slice())
                        .unwrap_or_default()
                        .iter()
                        .map(parse_ty)
                        .collect::<Result<_, _>>()?,
                ),
                "enum" => {
                    let mut variants = Vec::new();
                    for v in def["variants"]
                        .as_array()
                        .map(|a| a.as_slice())
                        .unwrap_or_default()
                    {
                        let payload = if let Some(t) = v.get("tuple") {
                            Payload::Tuple(
                                t.as_array()
                                    .map(|a| a.as_slice())
                                    .unwrap_or_default()
                                    .iter()
                                    .map(parse_ty)
                                    .collect::<Result<_, _>>()?,
                            )
                        } else if let Some(f) = v.get("fields") {
                            Payload::Struct(parse_fields(f)?)
                        } else {
                            Payload::Unit
                        };
                        variants.push(Variant {
                            name: v["name"].as_str().ok_or("a variant name")?.to_string(),
                            index: v["index"].as_u64().ok_or("a variant index")? as u32,
                            payload,
                        });
                    }
                    TypeDef::Enum(variants)
                }
                other => return Err(format!("type `{name}`: unknown kind `{other}`")),
            };
            out.types.insert(name.clone(), parsed);
        }
        for (name, def) in payloads["schemas"].as_object().ok_or("payloads.schemas")? {
            let envelope = def["versioning"]
                .get("envelope")
                .and_then(|e| e["current"].as_u64())
                .map(|v| v as u16);
            let hash = (def["versioning"].as_str() == Some("track"))
                .then(|| def["hash"].as_str().map(str::to_string))
                .flatten();
            let sites = def["sites"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            out.payloads.insert(
                name.clone(),
                PayloadDef {
                    shape: parse_ty(&def["shape"])?,
                    envelope,
                    hash,
                    sites,
                },
            );
        }
        Ok(out)
    }

    pub fn get(&self, name: &str) -> Result<&TypeDef, String> {
        self.types
            .get(name)
            .ok_or_else(|| format!("the host contract has no payload type `{name}`"))
    }

    /// The variant `name` of enum `ty`.
    pub fn variant(&self, ty: &str, name: &str) -> Result<&Variant, String> {
        match self.get(ty)? {
            TypeDef::Enum(vs) => vs
                .iter()
                .find(|v| v.name == name)
                .ok_or_else(|| format!("`{ty}` has no variant `{name}`")),
            _ => Err(format!("`{ty}` is not an enum")),
        }
    }

    /// Every variant of enum `ty`.
    pub fn variants(&self, ty: &str) -> Result<Vec<Variant>, String> {
        match self.get(ty)? {
            TypeDef::Enum(vs) => Ok(vs.to_vec()),
            _ => Err(format!("`{ty}` is not an enum")),
        }
    }

    /// The fields of struct `ty`.
    pub fn fields(&self, ty: &str) -> Result<&[Field], String> {
        match self.get(ty)? {
            TypeDef::Struct(f) => Ok(f),
            _ => Err(format!("`{ty}` is not a struct")),
        }
    }
}
