//! The canonical ABI, from the reference implementation: a WIT function's core
//! signature (flattened parameters, results, a return area) and the memory layout of
//! WIT types, taken from `wit-parser` rather than tables of our own.

use patina_ir::{Import, ValTy};
use wit_parser::abi::{AbiVariant, WasmType};
use wit_parser::{Function, Resolve, SizeAlign, Type};

/// A WIT function as core wasm sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreSig {
    /// The import module (`manifold:entity/entity@0.2.0`), or the export's name.
    pub module: String,
    /// The import field (`take-events`), or empty for an export.
    pub name: String,
    pub params: Vec<ValTy>,
    pub results: Vec<ValTy>,
    /// The results are written to memory: for an import the caller passes the address
    /// as the last parameter; for an export the function returns it.
    pub retptr: bool,
    pub indirect_params: bool,
    /// The function answers with a `result`: it can refuse, and its caller must
    /// read whether it did.
    pub fallible: bool,
}

impl CoreSig {
    pub fn import(&self) -> Import {
        Import {
            module: self.module.clone(),
            name: self.name.clone(),
            params: self.params.clone(),
            results: self.results.clone(),
        }
    }
}

fn val(t: &WasmType) -> Result<ValTy, String> {
    Ok(match t {
        WasmType::I32 | WasmType::Pointer | WasmType::Length => ValTy::I32,
        WasmType::I64 | WasmType::PointerOrI64 => ValTy::I64,
        WasmType::F32 => ValTy::F32,
        WasmType::F64 => ValTy::F64,
    })
}

/// The interface `id` (`manifold:entity/entity@0.2.0`) and its function `func`
/// (`take-events`, or `[method]resource-bundle-handle.read-entity-component`).
pub fn function<'r>(
    resolve: &'r Resolve,
    interface: &str,
    func: &str,
) -> Result<&'r Function, String> {
    let (iid, _) = resolve
        .interfaces
        .iter()
        .find(|(id, _)| resolve.id_of(*id).as_deref() == Some(interface))
        .ok_or_else(|| format!("the host has no interface {interface}"))?;
    resolve.interfaces[iid]
        .functions
        .get(func)
        .ok_or_else(|| format!("{interface} has no function {func}"))
}

/// How a guest imports `interface#func`.
pub fn import_sig(resolve: &Resolve, interface: &str, func: &str) -> Result<CoreSig, String> {
    let f = function(resolve, interface, func)?;
    let sig = resolve.wasm_signature(AbiVariant::GuestImport, f);
    Ok(CoreSig {
        module: interface.to_string(),
        name: func.to_string(),
        params: sig.params.iter().map(val).collect::<Result<_, _>>()?,
        results: sig.results.iter().map(val).collect::<Result<_, _>>()?,
        retptr: sig.retptr,
        indirect_params: sig.indirect_params,
        fallible: f.result.is_some_and(|ty| is_result(resolve, ty)),
    })
}

/// Whether `ty` is a `result`, through its aliases.
fn is_result(resolve: &Resolve, mut ty: Type) -> bool {
    loop {
        let Type::Id(id) = ty else { return false };
        match &resolve.types[id].kind {
            wit_parser::TypeDefKind::Type(inner) => ty = *inner,
            wit_parser::TypeDefKind::Result(_) => return true,
            _ => return false,
        }
    }
}

/// How a guest exports `interface#func`: the core export is named
/// `interface#func`.
pub fn export_sig(resolve: &Resolve, interface: &str, func: &str) -> Result<CoreSig, String> {
    let f = function(resolve, interface, func)?;
    let sig = resolve.wasm_signature(AbiVariant::GuestExport, f);
    Ok(CoreSig {
        module: format!("{interface}#{func}"),
        name: String::new(),
        params: sig.params.iter().map(val).collect::<Result<_, _>>()?,
        results: sig.results.iter().map(val).collect::<Result<_, _>>()?,
        retptr: sig.retptr,
        indirect_params: sig.indirect_params,
        fallible: false,
    })
}

/// Sizes and alignments of a resolve's types, on wasm32.
pub struct Layouts {
    sa: SizeAlign,
}

impl Layouts {
    pub fn new(resolve: &Resolve) -> Self {
        let mut sa = SizeAlign::default();
        sa.fill(resolve);
        Layouts { sa }
    }

    pub fn size(&self, ty: &Type) -> u32 {
        self.sa.size(ty).size_wasm32() as u32
    }

    pub fn align(&self, ty: &Type) -> u32 {
        self.sa.align(ty).align_wasm32() as u32
    }

    /// The offsets of a record's fields (or a tuple's items), on wasm32.
    pub fn offsets<'a>(&self, types: impl IntoIterator<Item = &'a Type>) -> Vec<u32> {
        self.sa
            .field_offsets(types)
            .into_iter()
            .map(|(o, _)| o.size_wasm32() as u32)
            .collect()
    }

    /// Where a variant's payload starts, after its discriminant.
    pub fn payload_offset<'a>(
        &self,
        tag: wit_parser::Int,
        cases: impl IntoIterator<Item = Option<&'a Type>>,
    ) -> u32 {
        self.sa.payload_offset(tag, cases).size_wasm32() as u32
    }
}

/// Walking WIT types for their memory layout: what a host backend needs to read a
/// result out of a return area or a list element out of memory.
pub struct Types<'r> {
    pub resolve: &'r Resolve,
    pub layouts: Layouts,
}

impl<'r> Types<'r> {
    pub fn new(resolve: &'r Resolve) -> Self {
        Types {
            resolve,
            layouts: Layouts::new(resolve),
        }
    }

    /// Follow `type` aliases to the definition.
    fn def(&self, ty: &Type) -> Option<&'r wit_parser::TypeDefKind> {
        let mut ty = *ty;
        loop {
            let Type::Id(id) = ty else { return None };
            match &self.resolve.types[id].kind {
                wit_parser::TypeDefKind::Type(inner) => ty = *inner,
                k => return Some(k),
            }
        }
    }

    /// The type a function returns.
    pub fn result_of(&self, interface: &str, func: &str) -> Result<Type, String> {
        function(self.resolve, interface, func)?
            .result
            .ok_or_else(|| format!("{interface}#{func} returns nothing"))
    }

    /// The type of a function's parameter.
    pub fn param_of(&self, interface: &str, func: &str, param: &str) -> Result<Type, String> {
        function(self.resolve, interface, func)?
            .params
            .iter()
            .find(|p| p.name == param)
            .map(|p| p.ty)
            .ok_or_else(|| format!("{interface}#{func} has no parameter {param}"))
    }

    /// A record's field: its offset and type.
    pub fn field(&self, ty: &Type, name: &str) -> Result<(u32, Type), String> {
        let Some(wit_parser::TypeDefKind::Record(r)) = self.def(ty) else {
            return Err(format!("{ty:?} is not a record"));
        };
        let offsets = self.layouts.offsets(r.fields.iter().map(|f| &f.ty));
        r.fields
            .iter()
            .zip(offsets)
            .find(|(f, _)| f.name == name)
            .map(|(f, o)| (o, f.ty))
            .ok_or_else(|| format!("the record has no field {name}"))
    }

    /// An option's payload: its offset after the discriminant, and its type.
    pub fn option_payload(&self, ty: &Type) -> Result<(u32, Type), String> {
        let Some(wit_parser::TypeDefKind::Option(inner)) = self.def(ty) else {
            return Err(format!("{ty:?} is not an option"));
        };
        let off = self
            .layouts
            .payload_offset(wit_parser::Int::U8, [None, Some(inner)]);
        Ok((off, *inner))
    }

    /// A result's payload offset and its `ok` and `err` types.
    pub fn result_payload(&self, ty: &Type) -> Result<(u32, Option<Type>, Option<Type>), String> {
        let Some(wit_parser::TypeDefKind::Result(r)) = self.def(ty) else {
            return Err(format!("{ty:?} is not a result"));
        };
        let off = self
            .layouts
            .payload_offset(wit_parser::Int::U8, [r.ok.as_ref(), r.err.as_ref()]);
        Ok((off, r.ok, r.err))
    }

    /// A list's element type.
    pub fn list_element(&self, ty: &Type) -> Result<Type, String> {
        match self.def(ty) {
            Some(wit_parser::TypeDefKind::List(t)) => Ok(*t),
            _ => Err(format!("{ty:?} is not a list")),
        }
    }

    /// A variant case's discriminant.
    pub fn case(&self, ty: &Type, name: &str) -> Result<u32, String> {
        match self.def(ty) {
            Some(wit_parser::TypeDefKind::Variant(v)) => v
                .cases
                .iter()
                .position(|c| c.name == name)
                .map(|i| i as u32)
                .ok_or_else(|| format!("the variant has no case {name}")),
            Some(wit_parser::TypeDefKind::Enum(e)) => e
                .cases
                .iter()
                .position(|c| c.name == name)
                .map(|i| i as u32)
                .ok_or_else(|| format!("the enum has no case {name}")),
            _ => Err(format!("{ty:?} is not a variant")),
        }
    }

    /// A variant's or an enum's cases in order: each name, and what it carries.
    pub fn cases(&self, ty: &Type) -> Result<Vec<(String, Option<Type>)>, String> {
        match self.def(ty) {
            Some(wit_parser::TypeDefKind::Variant(v)) => {
                Ok(v.cases.iter().map(|c| (c.name.clone(), c.ty)).collect())
            }
            Some(wit_parser::TypeDefKind::Enum(e)) => {
                Ok(e.cases.iter().map(|c| (c.name.clone(), None)).collect())
            }
            _ => Err(format!("{ty:?} is not a variant")),
        }
    }

    /// Whether `ty` is a string, through its aliases.
    pub fn is_string(&self, ty: &Type) -> bool {
        let mut ty = *ty;
        loop {
            match ty {
                Type::String => return true,
                Type::Id(id) => match &self.resolve.types[id].kind {
                    wit_parser::TypeDefKind::Type(inner) => ty = *inner,
                    _ => return false,
                },
                _ => return false,
            }
        }
    }

    pub fn size(&self, ty: &Type) -> u32 {
        self.layouts.size(ty)
    }

    /// A variant's payload offset, after its discriminant.
    pub fn variant_payload(&self, ty: &Type) -> Result<u32, String> {
        match self.def(ty) {
            Some(wit_parser::TypeDefKind::Variant(v)) => Ok(self
                .layouts
                .payload_offset(v.tag(), v.cases.iter().map(|c| c.ty.as_ref()))),
            _ => Err(format!("{ty:?} is not a variant")),
        }
    }

    /// The core values `ty` flattens into.
    pub fn flat(&self, ty: &Type) -> Result<Vec<ValTy>, String> {
        let mut storage = [WasmType::I32; 64];
        let mut flat = wit_parser::abi::FlatTypes::new(&mut storage);
        if !self.resolve.push_flat(ty, &mut flat) {
            return Err(format!("{ty:?} flattens past the limit"));
        }
        flat.to_vec().iter().map(val).collect()
    }
}
