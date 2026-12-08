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
    let import =
        |member: &str, named: &Option<String>, shape: &str| -> Result<Option<CoreSig>, String> {
            named
                .as_deref()
                .map(|n| members::import(resolve, &format!("mods.{member}"), n, shape, version))
                .transpose()
        };
    let call = match (import("call", &mods.call, CALL_SHAPE)?, &mods.serve) {
        (Some(sig), Some(serve)) => {
            let f = super::super::tasks_load::export(resolve, world, serve)?;
            let found = members::shape_of(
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
