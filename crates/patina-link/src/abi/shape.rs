//! How a Patina value and a WIT value correspond: a [`Shape`], worked out once per
//! host function when the host is loaded, which the lowering then follows without
//! asking either type system again.

use patina_ir::{Operand, ValTy};
use patina_sema::{HostPrelude, Repr, Ty};
use patina_wasm::abi::Layouts;
use wit_parser::{Resolve, Type, TypeDefKind};

/// A WIT integer a Patina `int` (an `i64`) is passed as. A value that doesn't fit
/// the narrower ones traps rather than reach the host cut short.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntWidth {
    S64,
    U64,
    S32,
    U32,
    S8,
    U8,
}

impl IntWidth {
    /// Its range, for the narrower ones.
    pub fn range(self) -> Option<(i64, i64)> {
        match self {
            IntWidth::S64 | IntWidth::U64 => None,
            IntWidth::S32 => Some((i64::from(i32::MIN), i64::from(i32::MAX))),
            IntWidth::U32 => Some((0, i64::from(u32::MAX))),
            IntWidth::S8 => Some((-128, 127)),
            IntWidth::U8 => Some((0, 255)),
        }
    }

    /// Whether it widens back to an `i64` with its sign.
    pub fn signed(self) -> bool {
        matches!(self, IntWidth::S64 | IntWidth::S32 | IntWidth::S8)
    }
}

/// A record's field, as the lowering reads it: where its Patina values are among
/// the struct's, where it is in the WIT record's memory, and its shape. Fields are
/// listed in the WIT record's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// The first of its values among the struct's flat values.
    pub at: usize,
    /// Its offset in the record's memory.
    pub offset: u32,
    pub shape: Shape,
}

/// How a Patina value is carried as a WIT value: the pairs the generic backend
/// lowers. Each knows its Patina flat values ([`patina_ir::lower::flat`]) and its
/// canonical flat values and memory layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    /// An `int` (or a host handle, carried as an int) as a WIT integer.
    Int(IntWidth),
    /// The host's carrier (its entity type) as a `u64` or `s64`: Patina carries a
    /// handle and a lasting id, and a generic host's handle is both, so the handle
    /// goes out and comes back as the two.
    Carrier(IntWidth),
    /// A `float` as an `f64`.
    F64,
    /// A `float` as an `f32`: rounded to the nearest on the way out, exact on the
    /// way back.
    F32,
    /// A `bool` as a `bool`.
    Bool,
    /// A `string` as a `string`: its bytes and their count, both ways.
    Str,
    /// An enum as a WIT `enum`, matched by case name: `to_wit[case]` is the WIT
    /// case of each Patina case, `to_patina` the other way.
    Enum {
        to_wit: Vec<u32>,
        to_patina: Vec<u32>,
    },
    /// A struct as a `record`, matched by field name.
    Record(Vec<Field>),
    /// A `T?` as an `option<T>`. `niche` is the Patina value that means none when
    /// `T` carries one ([`Ty::has_niche`]); otherwise the Patina value says first
    /// whether it is there. `payload` is where `T` is in the option's memory.
    Option {
        inner: Box<Shape>,
        niche: Option<Operand>,
        payload: u32,
    },
    /// A `[T]` as a `list<T>`. Patina rows are eight bytes a flat value
    /// ([`patina_ir::lower::list_stride`]); WIT elements are `size` bytes,
    /// aligned to `align`.
    List {
        elem: Box<Shape>,
        stride: u32,
        size: u32,
        align: u32,
    },
}

impl Shape {
    /// How many flat values the Patina side has.
    pub fn patina_len(&self) -> usize {
        match self {
            Shape::Int(_) | Shape::F64 | Shape::F32 | Shape::Bool | Shape::Enum { .. } => 1,
            Shape::Str | Shape::List { .. } | Shape::Carrier(_) => 2,
            Shape::Record(fields) => fields.iter().map(|f| f.shape.patina_len()).sum(),
            Shape::Option { inner, niche, .. } => inner.patina_len() + usize::from(niche.is_none()),
        }
    }

    /// The Patina side's flat values' types.
    pub fn patina_flat(&self) -> Vec<ValTy> {
        match self {
            Shape::Int(_) => vec![ValTy::I64],
            Shape::Carrier(_) => vec![ValTy::I64, ValTy::I64],
            Shape::F64 | Shape::F32 => vec![ValTy::F64],
            Shape::Bool | Shape::Enum { .. } => vec![ValTy::I32],
            Shape::Str | Shape::List { .. } => vec![ValTy::I32, ValTy::I32],
            Shape::Record(fields) => {
                let mut v = vec![ValTy::I32; self.patina_len()];
                for f in fields {
                    for (k, t) in f.shape.patina_flat().into_iter().enumerate() {
                        v[f.at + k] = t;
                    }
                }
                v
            }
            Shape::Option { inner, niche, .. } => {
                let mut v = if niche.is_none() {
                    vec![ValTy::I32]
                } else {
                    vec![]
                };
                v.extend(inner.patina_flat());
                v
            }
        }
    }

    /// The canonical ABI's flat values' types, in WIT order.
    pub fn canonical_flat(&self) -> Vec<ValTy> {
        match self {
            Shape::Int(IntWidth::S64 | IntWidth::U64) | Shape::Carrier(_) => vec![ValTy::I64],
            Shape::Int(_) | Shape::Bool | Shape::Enum { .. } => vec![ValTy::I32],
            Shape::F64 => vec![ValTy::F64],
            Shape::F32 => vec![ValTy::F32],
            Shape::Str | Shape::List { .. } => vec![ValTy::I32, ValTy::I32],
            Shape::Record(fields) => fields
                .iter()
                .flat_map(|f| f.shape.canonical_flat())
                .collect(),
            Shape::Option { inner, .. } => {
                let mut v = vec![ValTy::I32];
                v.extend(inner.canonical_flat());
                v
            }
        }
    }
}

/// What a shape is matched against: the host's WIT and the prelude's types.
pub struct Matcher<'a> {
    pub resolve: &'a Resolve,
    pub layouts: &'a Layouts,
    pub prelude: &'a HostPrelude,
}

/// A WIT type's definition, through its aliases; `None` for a primitive.
pub fn def<'r>(resolve: &'r Resolve, ty: &Type) -> Option<&'r TypeDefKind> {
    let mut ty = *ty;
    loop {
        let Type::Id(id) = ty else { return None };
        match &resolve.types[id].kind {
            TypeDefKind::Type(inner) => ty = *inner,
            k => return Some(k),
        }
    }
}

/// A WIT type through its aliases (`type key = string` is a `string`).
pub fn unalias(resolve: &Resolve, ty: &Type) -> Type {
    let mut ty = *ty;
    while let Type::Id(id) = ty {
        match &resolve.types[id].kind {
            TypeDefKind::Type(inner) => ty = *inner,
            _ => break,
        }
    }
    ty
}

/// A Patina name as WIT spells it: `in_out` is `in-out`.
pub fn kebab(name: &str) -> String {
    name.replace('_', "-")
}

/// A Patina type, named for a message.
fn patina_name(ty: Ty) -> &'static str {
    match ty {
        Ty::Int => "int",
        Ty::Float => "float",
        Ty::Bool => "bool",
        Ty::Str => "string",
        Ty::Enum(_) => "an enum",
        Ty::Struct(_) => "a struct",
        Ty::Opt(_) => "an optional value",
        Ty::List(_) => "a list",
        Ty::Map(_) => "a map",
        Ty::Host(_) => "a host type",
        _ => "this type",
    }
}

/// A WIT type, named for a message.
pub fn wit_name(resolve: &Resolve, ty: &Type) -> String {
    match ty {
        Type::Bool => "bool".into(),
        Type::U8 => "u8".into(),
        Type::U16 => "u16".into(),
        Type::U32 => "u32".into(),
        Type::U64 => "u64".into(),
        Type::S8 => "s8".into(),
        Type::S16 => "s16".into(),
        Type::S32 => "s32".into(),
        Type::S64 => "s64".into(),
        Type::F32 => "f32".into(),
        Type::F64 => "f64".into(),
        Type::Char => "char".into(),
        Type::String => "string".into(),
        Type::ErrorContext => "error-context".into(),
        Type::Id(id) => {
            let t = &resolve.types[*id];
            match (&t.name, &t.kind) {
                (Some(n), _) => n.clone(),
                (None, TypeDefKind::List(_)) => "a list".into(),
                (None, TypeDefKind::Option(_)) => "an option".into(),
                (None, TypeDefKind::Result(_)) => "a result".into(),
                (None, TypeDefKind::Tuple(_)) => "a tuple".into(),
                (None, _) => "an anonymous type".into(),
            }
        }
    }
}

impl Matcher<'_> {
    /// How Patina type `ty` is carried as WIT type `wit`, or why it can't be.
    pub fn shape(&self, ty: Ty, wit: &Type) -> Result<Shape, String> {
        let wit = &unalias(self.resolve, wit);
        let mismatch = || {
            format!(
                "Patina's {} doesn't lower to WIT `{}` in the generic backend",
                patina_name(ty),
                wit_name(self.resolve, wit)
            )
        };
        let handle = matches!(ty, Ty::Host(h) if matches!(h.repr, Repr::Handle | Repr::Placed));
        match (ty, wit) {
            (Ty::Int, Type::S64) => Ok(Shape::Int(IntWidth::S64)),
            (Ty::Int, Type::U64) => Ok(Shape::Int(IntWidth::U64)),
            (Ty::Int, Type::S32) => Ok(Shape::Int(IntWidth::S32)),
            (Ty::Int, Type::U32) => Ok(Shape::Int(IntWidth::U32)),
            (Ty::Int, Type::S8) => Ok(Shape::Int(IntWidth::S8)),
            (Ty::Int, Type::U8) => Ok(Shape::Int(IntWidth::U8)),
            (_, Type::U64) if handle => Ok(Shape::Int(IntWidth::U64)),
            (_, Type::S64) if handle => Ok(Shape::Int(IntWidth::S64)),
            (t, Type::U64) if t.is_carrier() => Ok(Shape::Carrier(IntWidth::U64)),
            (t, Type::S64) if t.is_carrier() => Ok(Shape::Carrier(IntWidth::S64)),
            // A float, or a quantity in its unit (a `distance` in metres, an
            // `angle` in radians, a `time` in seconds).
            (t, Type::F64) if t.is_floating() => Ok(Shape::F64),
            (t, Type::F32) if t.is_floating() => Ok(Shape::F32),
            (Ty::Host(h), Type::Id(_)) if h.repr.layout().is_some() => {
                self.flat_shape(ty, wit).ok_or_else(mismatch)?
            }
            (Ty::Bool, Type::Bool) => Ok(Shape::Bool),
            (Ty::Str, Type::String) => Ok(Shape::Str),
            (Ty::Enum(e), Type::Id(_)) => self.enum_shape(e, wit).ok_or_else(mismatch)?,
            (Ty::Struct(s), Type::Id(_)) => {
                let Some(TypeDefKind::Record(r)) = def(self.resolve, wit) else {
                    return Err(mismatch());
                };
                let offsets = self.layouts.offsets(r.fields.iter().map(|f| &f.ty));
                if r.fields.len() != s.fields.len() {
                    return Err(format!(
                        "struct `{}` has {} fields and WIT `{}` {}",
                        s.name,
                        s.fields.len(),
                        wit_name(self.resolve, wit),
                        r.fields.len()
                    ));
                }
                let mut fields = Vec::new();
                for (f, offset) in r.fields.iter().zip(offsets) {
                    let Some(i) = s.fields.iter().position(|(n, _)| kebab(n) == f.name) else {
                        return Err(format!("struct `{}` has no field `{}`", s.name, f.name));
                    };
                    let at = s.fields[..i]
                        .iter()
                        .map(|(_, t)| patina_ir::lower::flat(*t).len())
                        .sum();
                    let shape = self
                        .shape(s.fields[i].1, &f.ty)
                        .map_err(|e| format!("field `{}`: {e}", f.name))?;
                    fields.push(Field { at, offset, shape });
                }
                Ok(Shape::Record(fields))
            }
            (Ty::Opt(inner), Type::Id(_)) => {
                let Some(TypeDefKind::Option(w)) = def(self.resolve, wit) else {
                    return Err(mismatch());
                };
                let inner_shape = self.shape(*inner, w)?;
                let niche = inner.has_niche().then(|| {
                    patina_ir::lower::none_of(ty)
                        .into_iter()
                        .next()
                        .expect("a niche is one value")
                });
                let payload = self
                    .layouts
                    .payload_offset(wit_parser::Int::U8, [None, Some(w)]);
                Ok(Shape::Option {
                    inner: Box::new(inner_shape),
                    niche,
                    payload,
                })
            }
            (Ty::List(item), Type::Id(_)) => {
                let Some(TypeDefKind::List(w)) = def(self.resolve, wit) else {
                    return Err(mismatch());
                };
                let elem = self.shape(*item, w)?;
                if matches!(elem, Shape::List { .. } | Shape::Option { .. }) {
                    return Err(format!(
                        "a list of {} isn't lowered by the generic backend yet",
                        wit_name(self.resolve, w)
                    ));
                }
                Ok(Shape::List {
                    elem: Box::new(elem),
                    stride: patina_ir::lower::list_stride(*item),
                    size: self.layouts.size(w),
                    align: self.layouts.align(w),
                })
            }
            _ => Err(mismatch()),
        }
    }

    /// A host type of a flat layout (`"vec3": { "flat": ["f64", "f64", "f64"] }`)
    /// matched to a WIT `record` of as many fields, slot by slot in order: a float
    /// slot as an `f64` or `f32`, a whole one as any WIT integer an `int` is.
    fn flat_shape(&self, ty: Ty, wit: &Type) -> Option<Result<Shape, String>> {
        let Some(TypeDefKind::Record(r)) = def(self.resolve, wit) else {
            return None;
        };
        let slots = patina_ir::lower::flat(ty);
        if r.fields.len() != slots.len() {
            return Some(Err(format!(
                "`{ty}` has {} values and WIT `{}` {} fields",
                slots.len(),
                wit_name(self.resolve, wit),
                r.fields.len()
            )));
        }
        let offsets = self.layouts.offsets(r.fields.iter().map(|f| &f.ty));
        let mut fields = Vec::new();
        for (at, ((f, offset), slot)) in r.fields.iter().zip(offsets).zip(slots).enumerate() {
            let as_ty = match slot {
                ValTy::F64 => Ty::Float,
                ValTy::I64 => Ty::Int,
                _ => {
                    return Some(Err(format!(
                        "`{ty}`'s value {at} is no float or whole number: the generic backend \
                         carries a flat layout of those only"
                    )));
                }
            };
            match self.shape(as_ty, &f.ty) {
                Ok(shape) => fields.push(Field { at, offset, shape }),
                Err(e) => return Some(Err(format!("field `{}`: {e}", f.name))),
            }
        }
        Some(Ok(Shape::Record(fields)))
    }

    /// An enum matched to a WIT `enum` with the same case names, in any order.
    fn enum_shape(&self, e: u16, wit: &Type) -> Option<Result<Shape, String>> {
        let Some(TypeDefKind::Enum(w)) = def(self.resolve, wit) else {
            return None;
        };
        let sig = self.prelude.enums.get(usize::from(e))?;
        if w.cases.len() > 256 {
            return Some(Err(format!(
                "WIT `{}` has more than 256 cases: the generic backend reads one byte",
                wit_name(self.resolve, wit)
            )));
        }
        let wit_cases: Vec<&str> = w.cases.iter().map(|c| c.name.as_str()).collect();
        let mut to_wit = Vec::new();
        for case in &sig.cases {
            match wit_cases.iter().position(|c| *c == kebab(case)) {
                Some(i) => to_wit.push(i as u32),
                None => {
                    return Some(Err(format!(
                        "enum `{}`'s case `{case}` isn't a case of WIT `{}`",
                        sig.name,
                        wit_name(self.resolve, wit)
                    )));
                }
            }
        }
        let mut to_patina = Vec::new();
        for c in &wit_cases {
            match sig.cases.iter().position(|p| kebab(p) == *c) {
                Some(i) => to_patina.push(i as u32),
                None => {
                    return Some(Err(format!(
                        "WIT `{}`'s case `{c}` isn't a case of enum `{}`",
                        wit_name(self.resolve, wit),
                        sig.name
                    )));
                }
            }
        }
        Some(Ok(Shape::Enum { to_wit, to_patina }))
    }
}
