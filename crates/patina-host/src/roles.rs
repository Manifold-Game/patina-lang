//! The roles a host gives its prelude's globals, types and events, its asset kinds and
//! the kinds its saved state is told in: the profile's `globals`, `event_roles`,
//! `asset_roles` and `saved_kinds` tables and the type section's `roles` table.
//!
//! Some of the core's rules are about one of a host's globals or types: `all(T)` finds
//! the mod's units in the host's world, a data script names a unit of that world, a
//! `var` split fails with the host's conserved error, `Cell(x:, y:, z:)` makes the
//! host's whole-number place. The core never names the global or the type: the host
//! says which of its prelude's names plays each role.
//!
//! ```json
//! "globals": { "world": "stage", "data": "records" },
//! "types": { "roles": { "place": "Spot", "cell": "Tile", "conserved_error": "Short" } },
//! "event_roles": { "settings_changed": "retuned" },
//! "asset_roles": { "narrowed_carries": "crew_part" },
//! "saved_kinds": { "handle": "Actor", "asset": "Asset" }
//! ```
//!
//! A role the host doesn't fill is a rule its scripts never meet: a host with no
//! `world` global has no `all(T)`. Each role is filled once; a key no role has is an
//! error when the profile loads.

use std::collections::BTreeMap;

use serde_json::Value as Json;

/// A role one of the prelude's globals (`host let`) plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GlobalRole {
    /// The whole place the mod's code runs in (`"world"`; Manifold's `world`): its
    /// `all(T)` and `count(T)` find the mod's units, its carrier holds the units a
    /// data script or a brain names (`world.Homes.has_bed`), and the functions the
    /// lowering marks `bare` are called on it by their bare names.
    World,
    /// The mod's data (`"data"`; Manifold's `data`): its `all(Kind)` gives every
    /// entry of a kind of data, and `revision(Kind)` the kind's revision.
    Data,
}

impl GlobalRole {
    /// Every role, with its key in the table.
    pub const ALL: &[(GlobalRole, &'static str)] =
        &[(GlobalRole::World, "world"), (GlobalRole::Data, "data")];

    /// The role's key in the `globals` table.
    pub fn key(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(r, _)| *r == self)
            .map_or("", |(_, k)| k)
    }
}

/// A role one of the prelude's types plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TypeRole {
    /// A place in the world, three floats (`"place"`; Manifold's `Vec3`): a
    /// carrier's position, a direction's value, a remembered position.
    Place,
    /// A cell of a grid, three whole numbers (`"cell"`; Manifold's `BlockPos`):
    /// written `Cell(x: 4, y: 64, z: -2)`, and moved by a [`TypeRole::CellOffset`].
    Cell,
    /// A step between cells (`"cell_offset"`; Manifold's `BlockOffset`): a cell plus
    /// or minus one is a cell.
    CellOffset,
    /// The enum a conserved amount's `split` of a `var` fails with
    /// (`"conserved_error"`; Manifold's `AmountError`).
    ConservedError,
    /// A group of players a group kind's entry is (`"group"`; Manifold's `Team`):
    /// kept by its lasting id, but no editor places one.
    Group,
    /// A thing an editor places in the world (`"marker"`; Manifold's `Marker`): a
    /// setting naming one of the mod's units is a placed thing that carries it.
    Marker,
    /// The enum of areas (`"area"`; Manifold's `Area`), which the lowering's
    /// `area_*` members work on: it may gain shapes later, so a match on it needs
    /// `else`.
    Area,
}

impl TypeRole {
    /// Every role, with its key in the table.
    pub const ALL: &[(TypeRole, &'static str)] = &[
        (TypeRole::Place, "place"),
        (TypeRole::Cell, "cell"),
        (TypeRole::CellOffset, "cell_offset"),
        (TypeRole::ConservedError, "conserved_error"),
        (TypeRole::Group, "group"),
        (TypeRole::Marker, "marker"),
        (TypeRole::Area, "area"),
    ];

    /// The role's key in the type section's `roles` table.
    pub fn key(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(r, _)| *r == self)
            .map_or("", |(_, k)| k)
    }
}

/// A role one of the prelude's events (`host event`) plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventRole {
    /// Heard by a unit when one of its own settings is tuned, reset, given a new
    /// default or cleared (`"settings_changed"`; Manifold's `settings_changed`): a
    /// unit with no settings never hears it (P0501).
    SettingsChanged,
}

impl EventRole {
    /// Every role, with its key in the table.
    pub const ALL: &[(EventRole, &'static str)] =
        &[(EventRole::SettingsChanged, "settings_changed")];

    /// The role's key in the `event_roles` table.
    pub fn key(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(r, _)| *r == self)
            .map_or("", |(_, k)| k)
    }
}

/// A role one of the host's asset kinds (the kinds of its data entries, `item`,
/// `sound`) plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AssetRole {
    /// The units every narrowed handle's carrier carries (`"narrowed_carries"`;
    /// Manifold's `player_component`, the units the archetype players join as
    /// lists): each entry's key is `<namespace>:<unit in snake case>`, and a unit
    /// it names is known to be on a narrowed handle without a `with`.
    NarrowedCarries,
}

impl AssetRole {
    /// Every role, with its key in the table.
    pub const ALL: &[(AssetRole, &'static str)] =
        &[(AssetRole::NarrowedCarries, "narrowed_carries")];

    /// The role's key in the `asset_roles` table.
    pub fn key(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(r, _)| *r == self)
            .map_or("", |(_, k)| k)
    }
}

/// A role one of the host's words for a saved field's kind plays: the kinds its
/// backend tells its runtime a part's fields are
/// (`patina_backend::PartKinds`), which the shape ledger and the reload shape keep.
/// The core's own kinds (`I64`, `U64`, `F64`, `Bool`, `String`, and `Option(…)`,
/// `List(…)`, `Record(…)`, `Enum(…)` around others) need no role. A host's kind that
/// plays none converts to no kind, itself included: the reload check says a var of it
/// starts again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SavedKindRole {
    /// A carrier's handle a var keeps (`"handle"`; Manifold's `EntityRef`): the
    /// same value in every build, so it carries over to itself.
    Handle,
    /// A reference to one of the host's assets, written with its registry
    /// (`"asset"`; Manifold's `AssetRef`, as `AssetRef(manifold:item)`): it carries
    /// over while its registry is the same.
    Asset,
}

impl SavedKindRole {
    /// Every role, with its key in the table.
    pub const ALL: &[(SavedKindRole, &'static str)] = &[
        (SavedKindRole::Handle, "handle"),
        (SavedKindRole::Asset, "asset"),
    ];

    /// The role's key in the `saved_kinds` table.
    pub fn key(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(r, _)| *r == self)
            .map_or("", |(_, k)| k)
    }
}

/// Read a role table (`"globals"` or `"roles"`): each role's key with the name that
/// plays it. `keys` are the roles there are; `what` names the table in an error.
pub(crate) fn read(
    j: Option<&Json>,
    keys: &[&str],
    what: &str,
) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    let Some(j) = j.filter(|j| !j.is_null()) else {
        return Ok(out);
    };
    let j = j
        .as_object()
        .ok_or_else(|| format!("surface: `{what}` is not an object"))?;
    for (role, name) in j {
        if !keys.contains(&role.as_str()) {
            return Err(format!(
                "surface: `{what}` has no role `{role}`; its roles are {}",
                keys.iter()
                    .map(|k| format!("`{k}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let name = name
            .as_str()
            .ok_or_else(|| format!("surface: `{what}.{role}` is not a name"))?;
        out.insert(role.clone(), name.to_string());
    }
    Ok(out)
}

/// The global roles' keys.
pub(crate) fn global_keys() -> Vec<&'static str> {
    GlobalRole::ALL.iter().map(|(_, k)| *k).collect()
}

/// The event roles' keys.
pub(crate) fn event_keys() -> Vec<&'static str> {
    EventRole::ALL.iter().map(|(_, k)| *k).collect()
}

/// The asset roles' keys.
pub(crate) fn asset_keys() -> Vec<&'static str> {
    AssetRole::ALL.iter().map(|(_, k)| *k).collect()
}

/// The saved-kind roles' keys.
pub(crate) fn saved_kind_keys() -> Vec<&'static str> {
    SavedKindRole::ALL.iter().map(|(_, k)| *k).collect()
}

/// The type roles' keys.
pub(crate) fn type_keys() -> Vec<&'static str> {
    TypeRole::ALL.iter().map(|(_, k)| *k).collect()
}
