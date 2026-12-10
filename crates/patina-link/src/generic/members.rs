//! The host functions a `guest` section names by their role (`guest.random`,
//! `guest.find.all`, `guest.mods.call`), each checked against the host's WIT to be
//! the shape its role needs when the host loads.

use patina_wasm::abi::CoreSig;
use wit_parser::{Resolve, Type, TypeDefKind, WorldId};

use crate::abi::shape::{def, unalias};

/// The host function `named` (`toy:host/random#draw`) that `guest.<role>` names, as
/// the module imports it, once its WIT is `shape` (`func(u64, u64, s64, s64) ->
/// s64`: [`shape_of`]'s spelling, parameter names left out).
pub(in crate::generic) fn import(
    resolve: &Resolve,
    role: &str,
    named: &str,
    shape: &str,
    version: &str,
) -> Result<CoreSig, String> {
    let (iface, func) = super::load::function_of(named, version)?;
    let f = patina_wasm::abi::function(resolve, &iface, &func)?;
    let found = shape_of(
        resolve,
        &f.params.iter().map(|p| p.ty).collect::<Vec<_>>(),
        f.result,
    );
    if found != shape {
        return Err(format!(
            "host.json: `guest.{role}` names `{named}`, which must be `{shape}`, not `{found}`"
        ));
    }
    patina_wasm::abi::import_sig(resolve, &iface, &func)
}

/// That the world's export `name`, which `guest.<role>` names, is `shape`
/// ([`shape_of`]'s spelling).
pub(in crate::generic) fn export(
    resolve: &Resolve,
    world: WorldId,
    role: &str,
    name: &str,
    shape: &str,
) -> Result<(), String> {
    let f = super::tasks_load::export(resolve, world, name)?;
    let found = shape_of(
        resolve,
        &f.params.iter().map(|p| p.ty).collect::<Vec<_>>(),
        f.result,
    );
    if found != shape {
        return Err(format!(
            "host.json: `guest.{role}` names `{name}`, which must be `{shape}`, not `{found}`"
        ));
    }
    Ok(())
}

/// A function's shape as WIT writes it, its parameters' names left out.
pub(in crate::generic) fn shape_of(
    resolve: &Resolve,
    params: &[Type],
    result: Option<Type>,
) -> String {
    let ps: Vec<String> = params.iter().map(|t| type_text(resolve, t)).collect();
    match result {
        None => format!("func({})", ps.join(", ")),
        Some(r) => format!("func({}) -> {}", ps.join(", "), type_text(resolve, &r)),
    }
}

/// A type as WIT writes it, as far as a `guest` member needs.
fn type_text(resolve: &Resolve, ty: &Type) -> String {
    let inner = |t: &Option<Type>| t.as_ref().map_or("_".into(), |t| type_text(resolve, t));
    match def(resolve, ty) {
        Some(TypeDefKind::List(t)) => format!("list<{}>", type_text(resolve, t)),
        Some(TypeDefKind::Option(t)) => format!("option<{}>", type_text(resolve, t)),
        Some(TypeDefKind::Result(r)) => format!("result<{}, {}>", inner(&r.ok), inner(&r.err)),
        Some(TypeDefKind::Tuple(t)) => {
            let ts: Vec<String> = t.types.iter().map(|t| type_text(resolve, t)).collect();
            format!("tuple<{}>", ts.join(", "))
        }
        Some(_) => "?".into(),
        None => match unalias(resolve, ty) {
            Type::U8 => "u8".into(),
            Type::U32 => "u32".into(),
            Type::U64 => "u64".into(),
            Type::S32 => "s32".into(),
            Type::S64 => "s64".into(),
            Type::F64 => "f64".into(),
            Type::Bool => "bool".into(),
            Type::String => "string".into(),
            _ => "?".into(),
        },
    }
}
