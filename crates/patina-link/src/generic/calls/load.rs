//! `guest.mods` checked against the host's WIT when the host loads.

use patina_host::description::GuestMods;
use patina_wasm::abi::CoreSig;
use wit_parser::{Resolve, WorldId};

use super::super::members;

/// What a host's `guest.mods` names, each checked to be the shape its role needs.
#[derive(Clone, Debug, Default)]
pub struct ModCalls {
    /// `call`'s import, and the name of the world's `serve` export.
    pub call: Option<(CoreSig, String)>,
    /// `loaded`'s import.
    pub loaded: Option<CoreSig>,
    /// `things`' import.
    pub things: Option<CoreSig>,
    /// `near`'s import: what offers a trait near a place.
    pub near: Option<CoreSig>,
    /// `raise`'s import, and the name of the world's `hear` export: events between
    /// mods ([`super::super::events`]).
    pub raise: Option<(CoreSig, String)>,
    /// `call-struct`'s import: a call through a trait value whose struct is another
    /// mod's ([`super::CALL_STRUCT`]), served through `serve`.
    pub call_struct: Option<CoreSig>,
}

/// The shape `call` and `serve` have.
const CALL_SHAPE: &str = "func(u64, u64, u64, list<u8>) -> result<list<u8>, list<u8>>";
const LOADED_SHAPE: &str = "func(string) -> bool";
const THINGS_SHAPE: &str = "func(u64, option<u64>) -> list<tuple<u64, u64>>";
const NEAR_SHAPE: &str = "func(u64, f64, f64, f64, f64) -> list<tuple<u64, u64>>";
const CALL_STRUCT_SHAPE: &str = "func(string, u64, list<u8>) -> result<list<u8>, list<u8>>";
/// The shape `raise` and `hear` have.
const RAISE_SHAPE: &str = "func(u64, u64, list<u8>)";

/// `guest.mods`, checked: each member's function in the WIT, of its shape.
pub(in crate::generic) fn mod_calls(
    resolve: &Resolve,
    world: WorldId,
    mods: &GuestMods,
    version: &str,
) -> Result<ModCalls, String> {
    let import =
        |member: &str, named: &Option<String>, shape: &str| -> Result<Option<CoreSig>, String> {
            named
                .as_deref()
                .map(|n| members::import(resolve, &format!("mods.{member}"), n, shape, version))
                .transpose()
        };
    let call = match (import("call", &mods.call, CALL_SHAPE)?, &mods.serve) {
        (Some(sig), Some(serve)) => {
            members::export(resolve, world, "mods.serve", serve, CALL_SHAPE)?;
            Some((sig, serve.clone()))
        }
        _ => None,
    };
    let raise = match (import("raise", &mods.raise, RAISE_SHAPE)?, &mods.hear) {
        (Some(sig), Some(hear)) => {
            members::export(resolve, world, "mods.hear", hear, RAISE_SHAPE)?;
            Some((sig, hear.clone()))
        }
        _ => None,
    };
    // A struct's function is served as any call into its mod is: through `serve`.
    let call_struct = match call {
        Some(_) => import("call-struct", &mods.call_struct, CALL_STRUCT_SHAPE)?,
        None => None,
    };
    Ok(ModCalls {
        call_struct,
        call,
        loaded: import("loaded", &mods.loaded, LOADED_SHAPE)?,
        things: import("things", &mods.things, THINGS_SHAPE)?,
        near: import("near", &mods.near, NEAR_SHAPE)?,
        raise,
    })
}
