//! `guest.mods` checked against the host's WIT when the host loads.

use patina_host::description::GuestMods;
use patina_wasm::abi::CoreSig;
use wit_parser::{Resolve, Type, TypeDefKind, WorldId};

use crate::abi::shape::{def, unalias};

/// What a host's `guest.mods` names, each checked to be the shape its role needs.
#[derive(Clone, Debug, Default)]
pub struct ModCalls {
    /// `call`'s import, and the name of the world's `serve` export.
    pub call: Option<(CoreSig, String)>,
    /// `loaded`'s import.
    pub loaded: Option<CoreSig>,
    /// `things`' import.
    pub things: Option<CoreSig>,
}

/// The shape `call` and `serve` have.
const CALL_SHAPE: &str = "func(u64, u64, u64, list<u8>) -> result<list<u8>, list<u8>>";
const LOADED_SHAPE: &str = "func(string) -> bool";
const THINGS_SHAPE: &str = "func(u64, option<u64>) -> list<tuple<u64, u64>>";

/// `guest.mods`, checked: each member's function in the WIT, of its shape.
pub(in crate::generic) fn mod_calls(
    resolve: &Resolve,
    world: WorldId,
    mods: &GuestMods,
    version: &str,
) -> Result<ModCalls, String> {
    let import = |member: &str,
                  named: &Option<String>,
                  shape: &str|
     -> Result<Option<CoreSig>, String> {
        let Some(named) = named else { return Ok(None) };
        let (iface, func) = super::super::load::function_of(named, version)?;
        let f = patina_wasm::abi::function(resolve, &iface, &func)?;
        let found = shape_of(
            resolve,
            &f.params.iter().map(|p| p.ty).collect::<Vec<_>>(),
            f.result,
        );
        if found != shape {
            return Err(format!(
                "host.json: `guest.mods.{member}` names `{named}`, which must be `{shape}`, not `{found}`"
            ));
        }
        patina_wasm::abi::import_sig(resolve, &iface, &func).map(Some)
    };
    let call = match (import("call", &mods.call, CALL_SHAPE)?, &mods.serve) {
        (Some(sig), Some(serve)) => {
            let f = super::super::tasks_load::export(resolve, world, serve)?;
            let found = shape_of(
                resolve,
                &f.params.iter().map(|p| p.ty).collect::<Vec<_>>(),
                f.result,
            );
            if found != CALL_SHAPE {
                return Err(format!(
                    "host.json: `guest.mods.serve` names `{serve}`, which must be `{CALL_SHAPE}`, not `{found}`"
                ));
            }
            Some((sig, serve.clone()))
        }
        _ => None,
    };
    Ok(ModCalls {
        call,
        loaded: import("loaded", &mods.loaded, LOADED_SHAPE)?,
        things: import("things", &mods.things, THINGS_SHAPE)?,
    })
}

/// A function's shape as WIT writes it, its parameters' names left out.
fn shape_of(resolve: &Resolve, params: &[Type], result: Option<Type>) -> String {
    let ps: Vec<String> = params.iter().map(|t| type_text(resolve, t)).collect();
    match result {
        None => format!("func({})", ps.join(", ")),
        Some(r) => format!("func({}) -> {}", ps.join(", "), type_text(resolve, &r)),
    }
}

/// A type as WIT writes it, as far as `guest.mods` needs.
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
            Type::U64 => "u64".into(),
            Type::S64 => "s64".into(),
            Type::Bool => "bool".into(),
            Type::String => "string".into(),
            _ => "?".into(),
        },
    }
}
