//! The type section of a host's surface profile (`"types"` in `surface`): how the
//! prelude's `host type`s are carried, the host's built-in handle types, the type of
//! the clock literal and the units the host adds.
//!
//! ```json
//! "types": {
//!   "reprs": {
//!     "thing": "entity",
//!     "spot": { "flat": ["f64", "f64", "f64"], "vector": true, "plain": true,
//!               "wire": ["float", "float", "float"] },
//!     "bag": { "flat": ["i32", "i64"], "unique": true, "counts": "beans" }
//!   },
//!   "handles": { "Actor": "carrier", "Pilot": "narrowed" },
//!   "narrow": "toy.find_pilot",
//!   "aliases": { "Owner": "Actor" },
//!   "clock": "Clock",
//!   "units": { "t": "ticks" },
//!   "crossing": ["Badge"],
//!   "lasting": { "Badge": "saved" },
//!   "traits": { "Gait": { "bytes": 32 } },
//!   "script": { "name": "Rule", "takes": "Pilot" },
//!   "roles": { "place": "Spot" }
//! }
//! ```
//!
//! The checker reads the prelude's `host type Spot: spot` through `reprs`, makes each
//! of `handles` a type scripts name without a declaration (as `int`), types a clock
//! literal (`20:00`) as `clock`, and lets a call between mods carry a value of the
//! prelude's `host type Badge: handle` by value. The words are the host's; each entry's value names the
//! core semantics they get.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value as Json;

/// One part of how a flat layout's value is written in a call between mods
/// ([`FlatDecl::wire`]): the value encoding's own vocabulary
/// (`docs/reference/value-encoding.md`, "Host value types").
pub use patina_wire::host::Part as WirePart;

/// The words of a host's types.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypeSurface {
    /// How a `host type X: <word>` of the prelude is carried: each word with a core
    /// carriage or a flat layout of the host's ([`ReprDecl`]). A word no entry names
    /// is read as the core carriage of its own name (`asset`).
    pub reprs: BTreeMap<String, ReprDecl>,
    /// The host's built-in handle types, each with its role (`"Entity": "carrier"`,
    /// `"Player": "narrowed"`). Scripts name them as they name `int`; a mod's own
    /// type can't take one's name.
    pub handles: BTreeMap<String, HandleRole>,
    /// Other names of a handle type (`"Holder": "Entity"`): the same type.
    pub aliases: BTreeMap<String, String>,
    /// The backend's entry a match on a carrier calls to narrow it (`"narrow"`):
    /// given the carrier's handle, whether it is the narrowed handle's, then the
    /// narrowed value's three other values (Manifold's `patina.host.find_player`:
    /// whether an entity is a player's body, and the player's peer and id). The
    /// narrowed handle's pattern (`Pilot =>`, `who: Pilot =>`) is this test. A host
    /// declares one exactly when it declares a narrowed handle.
    pub narrow: Option<String>,
    /// The type of the clock literal (`20:00`), when the host has one: a time of the
    /// host's day in whole seconds from midnight, named so in scripts.
    pub clock: Option<String>,
    /// Units the host adds to the core's (`ms s min h d deg rad turn m cm`): each
    /// word with what it measures ([`UnitDecl`]). The lexer glues every unit
    /// spelling it knows to a number; what a host unit means is the profile's.
    pub units: BTreeMap<String, UnitDecl>,
    /// The prelude's `handle` types whose value means the same thing in every mod's
    /// run (`"crossing": ["ItemId"]`), so a call between mods carries it as its value
    /// (`docs/reference/value-encoding.md`, "Host-run handles"). Another handle is
    /// one run's own and doesn't cross. A flat layout crosses when it declares its
    /// `wire` instead ([`FlatDecl::wire`]). A name no `handle` type of the prelude has
    /// names nothing (a prelude a host trims for a test may leave the type out).
    pub crossing: BTreeSet<String>,
    /// The prelude's types whose functions code calls on the type itself, by its
    /// name (`"type_calls": ["Loot"]`: `Loot.roll(…)`), beside a unique layout's
    /// (`ItemStack.mint(…)`).
    pub type_calls: BTreeSet<String>,
    /// How long a `handle` type's value lasts, where the host says
    /// (`"lasting": { "ItemId": "session", "WorldSpace": "saved" }`): what a unit's
    /// var may keep of it ([`Lasting`]). A handle it doesn't name is one machine's.
    pub lasting: BTreeMap<String, Lasting>,
    /// What the host says of the prelude's traits, by name (`"traits": { "Motion":
    /// { "bytes": 64 } }`; [`TraitDecl`]). A trait it doesn't name has no limit.
    pub traits: BTreeMap<String, TraitDecl>,
    /// The type a mod's data files name one of its functions by, when the host has
    /// one ([`ScriptDecl`]; Manifold's `Script`). None: no data names a function.
    pub script: Option<ScriptDecl>,
    /// The roles the prelude's types play, each role's key with the type's name
    /// (`"roles": { "place": "Vec3", "cell": "BlockPos" }`;
    /// [`crate::roles::TypeRole`]).
    pub roles: BTreeMap<String, String>,
}

/// What a host says of one of its prelude's traits.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct TraitDecl {
    /// The most bytes a struct offering the trait may take, when the host takes one
    /// as bytes of a fixed size (`"bytes": 64`; Manifold starts a `Motion` with at
    /// most 64). Its fields are counted at their largest, so a struct that could
    /// take more is refused (P0851) even when its values are small.
    pub bytes: Option<u32>,
}

/// The type a mod's data files name one of its functions by (`"script": { "name":
/// "Script", "takes": "Player" }`): a field of this type in a data kind's struct is
/// written `Script("world.Homes.has_bed")`, the function `has_bed` of the unit
/// `Homes` on the carrier of the host's world (the global whose role is
/// [`crate::roles::GlobalRole::World`]), and
/// code calls the field with one value of the type `takes` for a `bool`
/// (`condition(player)`). A name the mod's units don't answer to is the host's
/// to call, in the mod whose data wrote it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ScriptDecl {
    /// The type's name, as data and code write it (`Script`). A mod's own type of
    /// the name hides it.
    pub name: String,
    /// The type of the one value a call is given (`Player`): a handle the profile
    /// declares, or a type of the prelude.
    pub takes: String,
}

/// How long a `handle` type's value means the same thing: what a unit's var may keep
/// of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lasting {
    /// One machine's (a cue it played): only a var that machine's code keeps, on a
    /// local side, holds one (`"machine"`; a handle the host doesn't name).
    Machine,
    /// The session's (an item's id): a var that isn't saved holds one, since a
    /// reload may give the thing another (`"session"`).
    Session,
    /// For as long as the host keeps it, saves included (a world's space): any var
    /// holds one (`"saved"`).
    Saved,
}

/// How a prelude's `host type` of a representation word is carried.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReprDecl {
    /// One of the core's carriages, by its name: `asset`, `entity` (something an
    /// entity has), `entity_name`, `unit`, `placed` or `handle`.
    Core(String),
    /// A flat value of the host's own layout.
    Flat(FlatDecl),
}

/// A flat layout a host declares for its own value type (`"point": { "flat":
/// ["f64", "f64", "f64"], "vector": true }`): the machine values it is carried in,
/// and what the core may do with it. The checker reads the flags; lowering reads the
/// slots.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FlatDecl {
    /// The layout's name where the shape of a value kept across a wait is spelled
    /// out (`"name": "BlockPos"`): part of what a kept frame's bytes mean, so it
    /// stays as long as the layout does. The representation word by default.
    pub name: Option<String>,
    /// The machine values, in order.
    pub slots: Vec<Slot>,
    /// A value can't be copied, only handed over, and can't vanish (`"unique"`).
    pub unique: bool,
    /// What a unique value's count is in, as messages and the reload shape say it
    /// (`"counts": "items"`: "splits 3 items"); the core says `pieces` when the
    /// layout gives no word.
    pub counts: Option<String>,
    /// A vector of three numbers (`"vector"`): it adds, subtracts and compares axis
    /// by axis, as floats when its slots are floats and as whole numbers when they
    /// are whole.
    pub vector: bool,
    /// Carried to the host as plain values (`"plain"`): it may stand in a struct a
    /// host function takes by bytes, counted by its slots.
    pub plain: bool,
    /// How a value is kept across a wait, slot by slot, when that is not its slots
    /// as they are (`"kept": ["f64", "handle", "i64", "i32", "str"]`; [`Kept`]):
    /// a value holding an entity's handle keeps the lasting id after it, and finds
    /// the entity again when the frame is read.
    pub kept: Option<Vec<Kept>>,
    /// What the shape of a kept frame says of the value after its name, when it is
    /// kept as `kept` says (`"kept_note": "by id, with its region"`): part of what
    /// a kept frame's bytes mean, so a frame kept when the layout was another is
    /// not one of these.
    pub kept_note: Option<String>,
    /// How a value is written in a call between mods, slot by slot (`"wire":
    /// ["float", "float", "float"]`; [`WirePart`]): its encoding as host data, which
    /// the core's wire writes and a Rust code generator reads. A layout without one
    /// is written as nothing.
    pub wire: Option<Vec<WirePart>>,
}

/// How a flat layout's value keeps its slots across a wait ([`FlatDecl::kept`]).
/// Each covers one slot, but for [`Kept::Str`], which covers two.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kept {
    /// A 32-bit whole number (`"i32"`).
    I32,
    /// A 64-bit whole number (`"i64"`).
    I64,
    /// A 64-bit float (`"f64"`).
    F64,
    /// An entity's handle, not kept: the slot after it is the entity's lasting id,
    /// which finds it again (`"handle"`).
    Handle,
    /// Text: a pointer and a length, kept as the length and the bytes (`"str"`).
    Str,
}

/// One machine value of a flat layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    /// A 32-bit whole number (`"i32"`).
    I32,
    /// A 64-bit whole number (`"i64"`).
    I64,
    /// A 64-bit float (`"f64"`).
    F64,
}

/// The role of a handle type the host declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HandleRole {
    /// What the host's units are on (`"carrier"`): the type of a unit's holder, which
    /// a unit of the mod on another one is carried as. At most one.
    Carrier,
    /// The carrier narrowed (`"narrowed"`): a value of it is a carrier too, and a
    /// match on a carrier narrows to it (Manifold's `Player`, whose body is an
    /// `Entity`). At most one, and only with a carrier.
    Narrowed,
}

/// What a unit the host adds measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnitDecl {
    /// A count of the host's ticks (`"ticks"`): a time whose length is the host's,
    /// so no constant holds one. Code takes it where the host times it (a timer the
    /// host's dialect runs); anywhere else it is refused.
    Ticks,
}

impl TypeSurface {
    /// The handle type `name` names, through an alias: its canonical name and role.
    pub fn handle(&self, name: &str) -> Option<(&str, HandleRole)> {
        let name = self.aliases.get(name).map_or(name, String::as_str);
        self.handles
            .get_key_value(name)
            .map(|(n, r)| (n.as_str(), *r))
    }

    /// Whether `name` is a type the host builds in: a handle, an alias of one or the
    /// clock's type. A mod's own type can't take its name.
    pub fn is_built_in(&self, name: &str) -> bool {
        self.handle(name).is_some() || self.clock.as_deref() == Some(name)
    }

    /// The name of the prelude's type that plays `role`, if one does.
    pub fn type_for(&self, role: crate::roles::TypeRole) -> Option<&str> {
        self.roles.get(role.key()).map(String::as_str)
    }

    /// Whether `unit` is a host unit counting ticks.
    pub fn is_ticks(&self, unit: &str) -> bool {
        self.units.get(unit) == Some(&UnitDecl::Ticks)
    }

    /// Read the section's JSON.
    pub(crate) fn from_json(t: &Json) -> Result<TypeSurface, String> {
        let mut out = TypeSurface {
            clock: t.get("clock").and_then(Json::as_str).map(str::to_string),
            narrow: t.get("narrow").and_then(Json::as_str).map(str::to_string),
            ..TypeSurface::default()
        };
        for (word, v) in object(t, "reprs")? {
            out.reprs.insert(word.clone(), repr(&word, &v)?);
        }
        for (word, v) in object(t, "handles")? {
            let role = match v.as_str() {
                Some("carrier") => HandleRole::Carrier,
                Some("narrowed") => HandleRole::Narrowed,
                _ => {
                    return Err(format!(
                        "surface: handle `{word}` is `carrier` or `narrowed`, not {v}"
                    ));
                }
            };
            out.handles.insert(word, role);
        }
        for (word, v) in object(t, "aliases")? {
            let to = v
                .as_str()
                .ok_or_else(|| format!("surface: alias `{word}` names no handle"))?;
            out.aliases.insert(word, to.to_string());
        }
        for (word, v) in object(t, "units")? {
            let unit = match v.as_str() {
                Some("ticks") => UnitDecl::Ticks,
                _ => return Err(format!("surface: unit `{word}` measures `ticks`, not {v}")),
            };
            out.units.insert(word, unit);
        }
        out.crossing = type_names(t, "crossing")?;
        out.type_calls = type_names(t, "type_calls")?;
        for (name, v) in object(t, "lasting")? {
            let lasting = match v.as_str() {
                Some("machine") => Lasting::Machine,
                Some("session") => Lasting::Session,
                Some("saved") => Lasting::Saved,
                _ => {
                    return Err(format!(
                        "surface: `types`: `lasting` of `{name}` is `machine`, `session` or `saved`, not {v}"
                    ));
                }
            };
            out.lasting.insert(name.clone(), lasting);
        }
        for (name, v) in object(t, "traits")? {
            let bytes = match v.get("bytes") {
                None | Some(Json::Null) => None,
                Some(b) => Some(b.as_u64().and_then(|b| u32::try_from(b).ok()).ok_or_else(
                    || format!("surface: `types`: trait `{name}`'s `bytes` is a count, not {b}"),
                )?),
            };
            out.traits.insert(name.clone(), TraitDecl { bytes });
        }
        match t.get("script") {
            None | Some(Json::Null) => {}
            Some(v) => {
                let field = |key: &str| {
                    v.get(key)
                        .and_then(Json::as_str)
                        .map(str::to_string)
                        .ok_or_else(|| format!("surface: `types`: `script` names its `{key}`"))
                };
                out.script = Some(ScriptDecl {
                    name: field("name")?,
                    takes: field("takes")?,
                });
            }
        }
        out.roles = crate::roles::read(t.get("roles"), &crate::roles::type_keys(), "types.roles")?;
        out.validate()?;
        Ok(out)
    }

    /// One carrier at most, a narrowed handle only with one and with its `narrow`
    /// entry, aliases of declared handles, and no name both a handle and the
    /// clock's type.
    pub(crate) fn validate(&self) -> Result<(), String> {
        let count = |role| self.handles.values().filter(|r| **r == role).count();
        if count(HandleRole::Carrier) > 1 {
            return Err("surface: a host declares one `carrier` handle at most".into());
        }
        if count(HandleRole::Narrowed) > 1 {
            return Err("surface: a host declares one `narrowed` handle at most".into());
        }
        if count(HandleRole::Narrowed) == 1 && count(HandleRole::Carrier) == 0 {
            return Err(
                "surface: a `narrowed` handle narrows a `carrier` the host declares".into(),
            );
        }
        if (count(HandleRole::Narrowed) == 1) != self.narrow.is_some() {
            return Err(
                "surface: a `narrowed` handle and `narrow`, the entry that narrows to it, go together"
                    .into(),
            );
        }
        for (alias, to) in &self.aliases {
            if !self.handles.contains_key(to) {
                return Err(format!(
                    "surface: alias `{alias}` names a handle `{to}` the host doesn't declare"
                ));
            }
            if self.handles.contains_key(alias) {
                return Err(format!("surface: `{alias}` is both a handle and an alias"));
            }
        }
        if let Some(clock) = &self.clock
            && (self.handles.contains_key(clock) || self.aliases.contains_key(clock))
        {
            return Err(format!(
                "surface: `{clock}` is both a handle and the clock's type"
            ));
        }
        Ok(())
    }
}

/// A representation word's entry: a core carriage's name, or a flat layout.
fn repr(word: &str, v: &Json) -> Result<ReprDecl, String> {
    if let Some(core) = v.as_str() {
        return Ok(ReprDecl::Core(core.to_string()));
    }
    let slots = v
        .get("flat")
        .and_then(Json::as_array)
        .ok_or_else(|| format!("surface: representation `{word}` is a word or has `flat`"))?
        .iter()
        .map(|s| match s.as_str() {
            Some("i32") => Ok(Slot::I32),
            Some("i64") => Ok(Slot::I64),
            Some("f64") => Ok(Slot::F64),
            _ => Err(format!(
                "surface: representation `{word}`: a slot is `i32`, `i64` or `f64`, not {s}"
            )),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let flag = |key: &str| v.get(key).and_then(Json::as_bool).unwrap_or(false);
    let kept = match v.get("kept") {
        None | Some(Json::Null) => None,
        Some(k) => Some(kept(word, k)?),
    };
    let wire = match v.get("wire") {
        None | Some(Json::Null) => None,
        Some(w) => Some(wire(word, w, &slots)?),
    };
    let flat = FlatDecl {
        name: v.get("name").and_then(Json::as_str).map(str::to_string),
        slots,
        unique: flag("unique"),
        counts: v.get("counts").and_then(Json::as_str).map(str::to_string),
        vector: flag("vector"),
        plain: flag("plain"),
        kept,
        kept_note: v
            .get("kept_note")
            .and_then(Json::as_str)
            .map(str::to_string),
        wire,
    };
    if flat.vector && (flat.slots.len() != 3 || flat.slots.windows(2).any(|w| w[0] != w[1])) {
        return Err(format!(
            "surface: representation `{word}` is a vector of three slots of one kind"
        ));
    }
    if let Some(kept) = &flat.kept {
        let covered = kept
            .iter()
            .map(|k| if *k == Kept::Str { 2 } else { 1 })
            .sum::<usize>();
        if covered != flat.slots.len() {
            return Err(format!(
                "surface: representation `{word}`: `kept` covers {covered} slots, not its {}",
                flat.slots.len()
            ));
        }
    }
    Ok(ReprDecl::Flat(flat))
}

/// A flat layout's `kept`: a list of the words of [`Kept`].
fn kept(word: &str, k: &Json) -> Result<Vec<Kept>, String> {
    let bad = || {
        format!(
            "surface: representation `{word}`: `kept` is a list of `i32`, `i64`, `f64`, `handle` and `str`"
        )
    };
    k.as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|p| match p.as_str() {
            Some("i32") => Ok(Kept::I32),
            Some("i64") => Ok(Kept::I64),
            Some("f64") => Ok(Kept::F64),
            Some("handle") => Ok(Kept::Handle),
            Some("str") => Ok(Kept::Str),
            _ => Err(bad()),
        })
        .collect()
}

/// A flat layout's `wire`: a list of [`WirePart`]'s words that covers `slots` in
/// order, each part over slots of its kind (an `int` over an `i64`, a `float`
/// over an `f64`, a `bool` over an `i32`, `text` over two `i32`s, a `varint` or a
/// `handle` over a whole number).
fn wire(word: &str, w: &Json, slots: &[Slot]) -> Result<Vec<WirePart>, String> {
    let words = WirePart::ALL.map(WirePart::word).join("`, `");
    let parts = w
        .as_array()
        .ok_or_else(|| format!("surface: representation `{word}`: `wire` is a list of `{words}`"))?
        .iter()
        .map(|p| {
            p.as_str().and_then(WirePart::from_word).ok_or_else(|| {
                format!("surface: representation `{word}`: a `wire` part is `{words}`, not {p}")
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut at = 0;
    for part in &parts {
        let over = slots.get(at..at + part.slots());
        let fits = matches!(
            (part, over),
            (WirePart::Int, Some([Slot::I64]))
                | (WirePart::Float, Some([Slot::F64]))
                | (WirePart::Bool, Some([Slot::I32]))
                | (
                    WirePart::Varint | WirePart::Handle,
                    Some([Slot::I32 | Slot::I64])
                )
                | (WirePart::Text, Some([Slot::I32, Slot::I32]))
        );
        if !fits {
            return Err(format!(
                "surface: representation `{word}`: `wire` part `{}` doesn't fit its slots at {at}",
                part.word()
            ));
        }
        at += part.slots();
    }
    if at != slots.len() {
        return Err(format!(
            "surface: representation `{word}`: `wire` covers {at} slots, not its {}",
            slots.len()
        ));
    }
    Ok(parts)
}

/// The object `key` of `t`, each word with its value (none: empty).
fn object(t: &Json, key: &str) -> Result<Vec<(String, Json)>, String> {
    match t.get(key) {
        None | Some(Json::Null) => Ok(Vec::new()),
        Some(Json::Object(m)) => Ok(m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
        Some(_) => Err(format!("surface: `types`: `{key}` is not an object")),
    }
}

#[cfg(test)]
#[path = "../tests/src/types_test.rs"]
mod tests;

/// A list of type names in the type section (`"crossing": ["ItemId"]`).
fn type_names(t: &Json, key: &str) -> Result<BTreeSet<String>, String> {
    let mut out = BTreeSet::new();
    match t.get(key) {
        None | Some(Json::Null) => {}
        Some(Json::Array(names)) => {
            for n in names {
                let n = n.as_str().ok_or_else(|| {
                    format!("surface: `types`: `{key}` is a list of type names, not {n}")
                })?;
                out.insert(n.to_string());
            }
        }
        Some(_) => return Err(format!("surface: `types`: `{key}` is a list of type names")),
    }
    Ok(out)
}
