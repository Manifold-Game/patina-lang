//! The events a host fires into a mod: its `surface.events` table.
//!
//! A host that tells scripts something happened (a key pressed, an entity hit)
//! declares each such event in its profile, with the values it carries:
//!
//! ```json
//! "surface": {
//!   "events": {
//!     "knock": { "values": [ { "name": "times", "type": "int" } ] }
//!   }
//! }
//! ```
//!
//! Each becomes a host event of the prelude (as `host event knock(times: int)` would
//! declare it): a unit's handler hears it (`on knock(times: int) { … }`) and a paused
//! call waits for it (`let n = wait knock`). The host fires one through the
//! world's export `guest.fire` names, with its values as bytes
//! (`patina_link::generic::Payload` writes them). A value's type is a type name as
//! a script writes it: `int`, `float`, `bool`, `string`, a quantity (`time`,
//! `distance`), the host's own types (`Entity`, `Vec3`) and the prelude's enums and
//! structs.

use serde_json::Value as Json;

/// One event a host fires (`surface.events.<name>`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostEventDecl {
    /// The values it carries, in order: each its name and its type's name.
    pub values: Vec<(String, String)>,
}

/// `surface.events`: each event's declaration, read from its JSON.
pub(crate) fn parse(name: &str, j: &Json) -> Result<HostEventDecl, String> {
    let mut values = Vec::new();
    match j.get("values") {
        None | Some(Json::Null) => {}
        Some(Json::Array(a)) => {
            for v in a {
                let field = |key: &str| {
                    v.get(key)
                        .and_then(Json::as_str)
                        .ok_or_else(|| format!("surface: event `{name}`: a value names no `{key}`"))
                };
                values.push((field("name")?.to_string(), field("type")?.to_string()));
            }
        }
        Some(_) => {
            return Err(format!(
                "surface: event `{name}`: `values` is not a list of `{{ \"name\", \"type\" }}`"
            ));
        }
    }
    Ok(HostEventDecl { values })
}
