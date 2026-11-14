//! The glue the ninth slice added: things made and found in the world. Spawning
//! (`entity.reserve-ids` and a spawn op), where a placed thing is, who an entity
//! belongs to, the entity a world's components are on, and the engine's path
//! follower (`manifold:entity/brain`).

use patina_ir::{Function, Module};

use crate::bindings::Lowering;
use crate::glue::Glue;

/// `(prefab key, len, x, y, z) -> (handle, lasting id)`: the handle is 0 until the
/// entity exists.
pub const SPAWN: &str = "patina.host.spawn";
/// `(lasting id) -> (x, y, z)`.
pub const PLACED_POSITION: &str = "patina.host.placed.position";
/// `(handle, lasting id) -> (present, peer, lasting id, body)`.
pub const OWNER: &str = "patina.host.owner";
/// `() -> (handle, lasting id)`.
pub const WORLD_CARRIER: &str = "patina.host.world.carrier";
/// `(handle, lasting id, path's lasting id)`.
pub const PATH_FOLLOW: &str = "patina.host.path.follow";
/// `(handle, lasting id) -> progress`.
pub const PATH_PROGRESS: &str = "patina.host.path.progress";

/// The function a lowering of this module's is called by.
pub fn name_of(l: &Lowering) -> &'static str {
    match l {
        Lowering::Spawn => SPAWN,
        Lowering::PlacedPosition => PLACED_POSITION,
        Lowering::Owner => OWNER,
        Lowering::WorldCarrier => WORLD_CARRIER,
        Lowering::PathFollow => PATH_FOLLOW,
        Lowering::PathProgress => PATH_PROGRESS,
        _ => "patina.host.world.none",
    }
}

impl Glue<'_> {
    /// The function behind one of this module's lowerings.
    pub fn world_fn(&self, _m: &mut Module, l: &Lowering) -> Result<Function, String> {
        Err(format!(
            "`{}` isn't built in this backend yet",
            name_of(l).trim_start_matches("patina.host.")
        ))
    }
}
