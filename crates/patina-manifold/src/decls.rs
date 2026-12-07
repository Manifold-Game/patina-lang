//! Components as parts, and the mod's declarations (host-api, "Compiling onto the
//! host"; script-host-access §1.6; settings-declarations §1).
//!
//! A component's server-only vars are its base part `<mod>:<component>`, which always
//! exists; each synced audience in use is a part `<mod>:<component>--<audience>`; its
//! settings are a settings-only part `<mod>:<component>--settings`, which the inspector
//! and `/entity set` edit and code only reads. Part keys and field names come from
//! source names, so an edit to a body never changes them and the engine reloads the
//! code live.

use crate::kinds::ManifoldKinds;
use std::collections::BTreeMap;

use patina_host::{HostBundle, Value};
use patina_sema::{Audience, Const, HostPrelude, Repr, Ty, UnitSig};

/// `CoinPurse` → `coin_purse`.
/// A dependency's component held under its mod's name (`beltworks.Conveyor`, X1)
/// is keyed by its own name.
pub fn snake(name: &str) -> String {
    let name = name.rsplit('.').next().unwrap_or(name);
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether the engine makes a data kind's words field a message at load, keyed as
/// its writer's (`data_words`, data-text-keys E1): a `text` field of the mod's
/// data is then `Words` in its schema and read as the engine's message.
pub fn data_words(bundle: &HostBundle) -> bool {
    bundle.description.features.get("data_words") == Some(&true)
}

/// Whether a data kind clients load may name an entry of a registry only servers
/// load (a loot table, a team kind), checked on the server at load and kept
/// unchecked on a client (`data_server_keys`; Patina question 25, the owner's
/// decision of 2026-12-05): such a field is then a `Key` in the mod's schema, else
/// its key as a `String`.
pub fn data_server_keys(bundle: &HostBundle) -> bool {
    bundle.description.features.get("data_server_keys") == Some(&true)
}

/// Whether the engine makes words written in data for a component field with the
/// role `Text` a message at load, keyed as their writer's (`component_words`,
/// data-text-keys E2): a text setting is then the engine's message, as a text var
/// is.
pub fn component_words(bundle: &HostBundle) -> bool {
    bundle.description.features.get("component_words") == Some(&true)
}

/// The engine's stable type id of a key: FNV-1a over its bytes
/// (`manifold_mod_types::type_id_hash`).
pub fn type_id(key: &str) -> u64 {
    patina_host::fnv1a(key.as_bytes(), patina_host::FNV_OFFSET)
}

/// One engine component a script component compiles into.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Part {
    /// `counter--public`.
    pub local_id: String,
    pub audience: Audience,
    /// The component's vars this part holds, by index; or its settings, for the
    /// settings part.
    pub vars: Vec<usize>,
    /// The settings part.
    pub settings: bool,
}

impl Part {
    pub fn key(&self, mod_id: &str) -> String {
        format!("{mod_id}:{}", self.local_id)
    }

    /// The type and starting value of member `i` of the part.
    pub fn member<'c>(&self, c: &'c UnitSig, i: usize) -> (&'c str, Ty, &'c Const) {
        if self.settings {
            let s = &c.settings[i];
            (&s.name, s.ty, &s.init)
        } else {
            let v = &c.vars[i];
            (&v.name, v.ty, &v.init)
        }
    }

    /// Its frame slot index (settings follow the vars).
    pub fn slot(&self, c: &UnitSig, i: usize) -> usize {
        if self.settings { c.vars.len() + i } else { i }
    }

    /// Whether a screen can read the part: a synced var's (a screen shows only a
    /// `sync` var, P0603). An optional whose none is a value its type never takes
    /// (`Task?`, a placed thing's, a handle's) travels in it as the engine's
    /// `Option`, so a screen reads none as nothing, not as that value [R9-4; the
    /// owner's decision, 2026-12-05].
    pub fn screen_reads(&self) -> bool {
        !self.settings && self.audience != Audience::Server
    }

    /// Whether member type `ty` of the part travels in the cell format
    /// ([`patina_link::start::in_cells`]): an optional of a niche tags itself in a part a
    /// screen reads ([`Self::screen_reads`]).
    pub fn in_cells(&self, ty: Ty) -> bool {
        patina_link::start::in_cells(ty) || (self.screen_reads() && tagged_niche(ty))
    }
}

/// Whether `ty` is an optional carried as its value, none being the value its type
/// never takes (`Task?`, `Team?`, `Cue?`), that is not an enum's: an optional enum
/// is the engine's `Option` wherever it is. In a part a screen reads it is an `Option`
/// too ([`Part::screen_reads`]) [R9-4].
pub fn tagged_niche(ty: Ty) -> bool {
    matches!(ty, Ty::Opt(t) if t.has_niche() && !matches!(*t, Ty::Enum(_)))
}

/// A component's parts: the base part first, then each synced audience in use, then
/// the settings.
pub fn parts(c: &UnitSig) -> Vec<Part> {
    // A struct's functions, or an extended type's, are no part of anything.
    if !c.is_attached() {
        return Vec::new();
    }
    let base = snake(&c.name);
    let mut out = vec![Part {
        local_id: base.clone(),
        audience: Audience::Server,
        vars: Vec::new(),
        settings: false,
    }];
    for (i, v) in c.vars.iter().enumerate() {
        let local_id = match v.audience.part_suffix() {
            // A client component's vars are each machine's own: a client-only part
            // beside its replicated one [P6; rung 14, E5].
            None if c.client.is_some() => format!("{base}--client"),
            None => base.clone(),
            Some(s) => format!("{base}--{s}"),
        };
        match out.iter_mut().find(|p| p.local_id == local_id) {
            Some(p) => p.vars.push(i),
            None => out.push(Part {
                local_id,
                audience: v.audience,
                vars: vec![i],
                settings: false,
            }),
        }
    }
    if !c.settings.is_empty() {
        out.push(Part {
            local_id: format!("{base}--settings"),
            audience: Audience::Server,
            vars: (0..c.settings.len()).collect(),
            settings: true,
        });
    }
    out
}

/// Where each of the mod's components keeps its vars and settings, for a paused
/// call woken by a change to one ([`patina_ir::lower::Names::watch_parts`]) [I5].
/// A block's state is in its cell, a client component's on each machine, and a
/// dependency's component's under that mod's keys: none of them is watched.
pub fn watch_parts(
    mod_id: &str,
    components: &[UnitSig],
) -> BTreeMap<String, patina_ir::lower::WatchParts> {
    components
        .iter()
        .filter(|c| {
            c.is_attached() && c.block().is_none() && c.client.is_none() && c.foreign.is_none()
        })
        .map(|c| {
            let ps = parts(c);
            let id = |p: &Part| type_id(&p.key(mod_id));
            let vars = (0..c.vars.len())
                .map(|i| {
                    ps.iter()
                        .find(|p| !p.settings && p.vars.contains(&i))
                        .map(id)
                })
                .collect();
            let settings = ps.iter().find(|p| p.settings).map(id);
            (
                c.name.clone(),
                patina_ir::lower::WatchParts { vars, settings },
            )
        })
        .collect()
}

/// Every key the mod gives the engine names one thing: two components whose names
/// become one part key (`CoinPurse` and `Coin_purse` are both `coin_purse`), two
/// amounts, or two motions of one key would share a codec, a schema or a step
/// function. The checker reports this at the second declaration (P0415); this is
/// the backend's own guard, so no module is ever linked with two things under one
/// name.
pub fn distinct_keys(
    components: &[UnitSig],
    amounts: &[String],
    motions: &[String],
) -> Result<(), String> {
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    let mut claim = |key: String, what: &str, name: &str| -> Result<(), String> {
        match seen.insert(key.clone(), name.to_string()) {
            Some(first) if first != name => Err(format!(
                "`{first}` and `{name}` are one {what} to the engine: both are `{key}` there"
            )),
            _ => Ok(()),
        }
    };
    for c in components.iter().filter(|c| c.is_attached()) {
        for p in parts(c) {
            claim(format!("part {}", p.local_id), "component", &c.name)?;
        }
    }
    for a in amounts {
        claim(format!("amount {}", snake(a)), "amount", a)?;
    }
    for m in motions {
        claim(format!("motion {}", snake(m)), "motion", m)?;
    }
    Ok(())
}

/// The registry an asset type's values resolve in, if the host keeps one.
fn asset_registry<'r>(
    ty: Ty,
    prelude: &HostPrelude,
    registries: &'r BTreeMap<String, String>,
) -> Option<&'r String> {
    let Ty::Host(h) = ty else { return None };
    if h.repr != Repr::Asset {
        return None;
    }
    let kind = prelude.types.get(h.id as usize)?.asset_kind.as_ref()?;
    registries.get(kind)
}

/// The registry an asset type `ty` resolves in, if it is one (items-1: an item
/// var's field type).
pub fn asset_registry_of<'r>(
    ty: Ty,
    prelude: &HostPrelude,
    registries: &'r BTreeMap<String, String>,
) -> Option<&'r String> {
    asset_registry(ty, prelude, registries)
}

/// A member's field kind (`FieldKindWire`).
fn field_kind(ty: Ty, prelude: &HostPrelude, registries: &BTreeMap<String, String>) -> Value {
    if let Some(r) = asset_registry(ty, prelude, registries) {
        return Value::variant("AssetRef", Value::str(r.clone()));
    }
    match ty {
        // A conserved amount's mirror: the host writes its cell's value here.
        Ty::Conserved(_) => Value::unit("U64"),
        // A place, a struct, or one that may be missing: a record, an optional [A4].
        Ty::Host(h) if h.repr.is_layout("point") => record_kind(
            ["x", "y", "z"]
                .into_iter()
                .map(|n| (n.to_string(), Ty::Float))
                .collect(),
            prelude,
            registries,
        ),
        // A block's place: three whole numbers [B6; areas].
        Ty::Host(h) if h.repr.is_layout("blockpos") => record_kind(
            ["x", "y", "z"]
                .into_iter()
                .map(|n| (n.to_string(), Ty::Int))
                .collect(),
            prelude,
            registries,
        ),
        Ty::Struct(s) => record_kind(s.fields.clone(), prelude, registries),
        Ty::Payload(p) => Value::variant(
            "Enum",
            Value::list(p.cases.iter().map(|(name, fields)| {
                Value::record([
                    ("name", Value::str(name.clone())),
                    (
                        "fields",
                        Value::list(fields.iter().map(|(n, t)| {
                            Value::record([
                                ("name", Value::str(n.clone())),
                                ("kind", field_kind(*t, prelude, registries)),
                            ])
                        })),
                    ),
                ])
            })),
        ),
        // One that may be missing, when it travels with a tag saying so: an
        // optional enum too, which the engine then knows as an enum or nothing.
        Ty::Opt(t) if !t.has_niche() || matches!(*t, Ty::Enum(_)) => {
            Value::variant("Option", field_kind(*t, prelude, registries))
        }
        // An entity a var holds: the engine's reference, which it sends to each
        // player's machine as that machine knows the entity.
        t if t.is_carrier() => Value::unit("EntityRef"),
        // A thing found through a trait, by its lasting form: an entity's
        // component (its offer and the engine's reference to the entity) or a
        // block's cell (its offer, its world and where) [C19; lang-core-2].
        Ty::Thing(_) => {
            let field =
                |n: &'static str, k: Value| Value::record([("name", Value::str(n)), ("kind", k)]);
            Value::variant(
                "Enum",
                Value::list([
                    Value::record([
                        ("name", Value::str("entity")),
                        (
                            "fields",
                            Value::list([
                                field("offer", Value::unit("U64")),
                                field("at", Value::unit("EntityRef")),
                            ]),
                        ),
                    ]),
                    Value::record([
                        ("name", Value::str("block")),
                        (
                            "fields",
                            Value::list([
                                field("offer", Value::unit("U64")),
                                field("world_hi", Value::unit("U64")),
                                field("world_lo", Value::unit("U64")),
                                field("x", Value::unit("I64")),
                                field("y", Value::unit("I64")),
                                field("z", Value::unit("I64")),
                            ]),
                        ),
                    ]),
                ]),
            )
        }
        // A moment: milliseconds since 1970, UTC (the engine's role says so).
        Ty::Int | Ty::Task | Ty::Moment | Ty::Opt(_) => Value::unit("I64"),
        t if t.is_clock() => Value::unit("I64"),
        // A placed thing, by its durable id: 0 until it is picked. A cue, by the id
        // its machine gave it [tags-and-cues].
        Ty::Host(h) if matches!(h.repr, Repr::Placed | Repr::Handle) => Value::unit("I64"),
        Ty::Bool => Value::unit("Bool"),
        Ty::Float
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate => Value::unit("F64"),
        // A list setting: the engine's list of its items' kind, an asset's
        // reference too [T3].
        Ty::List(item) => Value::variant("List", field_kind(*item, prelude, registries)),
        // A map: the engine's list of `{ key, value }` records in the order they
        // were added, which is the map's stored form [A5, Q2].
        Ty::Map(kv) => Value::variant(
            "List",
            record_kind(
                vec![("key".into(), kv.0), ("value".into(), kv.1)],
                prelude,
                registries,
            ),
        ),
        // A player: their durable id, with the role `Player` at its path.
        t if t.is_narrowed() => {
            Value::variant(
                "Record",
                Value::list(["hi", "lo"].into_iter().map(|n| {
                    Value::record([("name", Value::str(n)), ("kind", Value::unit("U64"))])
                })),
            )
        }
        // A stack in a row: what it shows, its kind's key and its count. The
        // stack is in the entry's cell [A5, A6].
        Ty::Host(h) if h.repr.is_layout("stack") => Value::variant(
            "Record",
            Value::list(
                [("kind", "String"), ("count", "I64")]
                    .into_iter()
                    .map(|(n, k)| {
                        Value::record([("name", Value::str(n)), ("kind", Value::unit(k))])
                    }),
            ),
        ),
        Ty::Enum(e) => Value::variant(
            "Enum",
            Value::list(prelude.enums[e as usize].cases.iter().map(|c| {
                Value::record([
                    ("name", Value::str(c.clone())),
                    ("fields", Value::List(vec![])),
                ])
            })),
        ),
        // Text: the engine's message, a key and its arguments, as its bytes, with
        // the role `Text` at its path: a screen shows it in its reader's language
        // [C11; screens-text-1].
        Ty::Text => Value::variant("List", Value::unit("U8")),
        _ => Value::unit("String"),
    }
}

/// Whether a part is declared as sent to players' machines: a synced audience's part
/// is, and so is the settings part of a component a predicted handler reaches
/// (`replicated_settings`, by snake-case name), which reads its settings on the
/// presser's machine too [P3]. The one definition of it: the declarations are
/// encoded from it and the reload check compares it (the engine changes who a part
/// is sent to only at a start).
/// A client component's vars part: on each client only, never sent [P6; rung 14].
pub fn client_vars_part(c: &UnitSig, part: &Part) -> bool {
    c.client.is_some() && !part.settings && part.local_id.ends_with("--client")
}

pub fn part_replicates(c: &UnitSig, part: &Part, replicated_settings: &[String]) -> bool {
    // A client component is on every machine that sees its entity: its part says it
    // is there, and its settings go with it [P6; rung 14]. Its vars are each
    // machine's own.
    (c.client.is_some() && !client_vars_part(c, part))
        || part.audience != Audience::Server
        || (part.settings && replicated_settings.contains(&snake(&c.name)))
}

/// A part's declared schema: each member's name and field kind, in order. The one
/// definition of it: the declarations are encoded from it, and the shape ledger
/// records it, so a part's persist version rises exactly when what the engine is
/// told of the part changes (decisions O5; the engine refuses a changed schema at an
/// unchanged version).
///
/// `setting_words`: the engine keys words data writes for a `Text`-role field
/// ([`component_words`]), so a text setting is its message, as a text var is.
pub fn part_schema(
    c: &UnitSig,
    part: &Part,
    prelude: &HostPrelude,
    registries: &BTreeMap<String, String>,
    setting_words: bool,
) -> Vec<(String, Value)> {
    part.vars
        .iter()
        .map(|&i| {
            let (name, ty, _) = part.member(c, i);
            // A setting's text is its words, as data writes them: a string to an
            // engine that doesn't key them [C11; screens-text-1; data-text-keys].
            let ty = if part.settings && !setting_words && ty == Ty::Text {
                Ty::Str
            } else {
                ty
            };
            // A placed thing a setting points at: the engine's entity reference, which
            // its `Reference` control needs [M1].
            if part.settings && c.settings[i].placed {
                return (name.to_string(), Value::unit("EntityRef"));
            }
            // An optional of a niche a screen reads: the engine's `Option` of its
            // value, so none is nothing there [R9-4].
            if let Ty::Opt(inner) = ty
                && part.in_cells(ty)
                && tagged_niche(ty)
            {
                let kind = field_kind(*inner, prelude, registries);
                return (name.to_string(), Value::variant("Option", kind));
            }
            (name.to_string(), field_kind(ty, prelude, registries))
        })
        .collect()
}

/// The postcard bytes of a part's starting value. An asset setting the host keeps
/// in a registry holds a dense id, unknown here: 0, with the key in
/// [`default_data`].
///
/// Each member's bytes are its starting cells as the part's encoder would write
/// them ([`crate::start`]): the frame a run starts from and these bytes are one
/// value.
///
/// `setting_words`: as [`part_schema`]'s, a text setting starts at its words'
/// message, the literal's key.
pub fn default_bytes(
    c: &UnitSig,
    part: &Part,
    prelude: &HostPrelude,
    registries: &BTreeMap<String, String>,
    text: Option<&patina_ir::text::TextForm>,
    setting_words: bool,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    // A setting's text is its words, as data writes them, on an engine that
    // doesn't key them [C11; screens-text-1; data-text-keys].
    let text = if part.settings && !setting_words {
        None
    } else {
        text
    };
    for &i in &part.vars {
        let (name, ty, init) = part.member(c, i);
        // A placed thing a setting points at: unset, an entity reference to nothing
        // (its handle and its lasting id, both 0) [M1].
        if part.settings && c.settings[i].placed {
            out.extend([0, 0]);
            continue;
        }
        // An asset, or a list of them: no reference (a dense id of 0, a list of
        // none), with the keys in [`default_data`].
        if asset_registry(ty, prelude, registries).is_some()
            || ty
                .item()
                .is_some_and(|t| asset_registry(t, prelude, registries).is_some())
        {
            out.push(0);
            continue;
        }
        // One that may be missing: `none`, or there with no reference yet, its key
        // in [`default_data`] [rung 13].
        if let Ty::Opt(t) = ty
            && asset_registry(*t, prelude, registries).is_some()
        {
            match init {
                Const::Asset(_) => out.extend([1, 0]),
                _ => out.push(0),
            }
            continue;
        }
        let cells =
            patina_link::start::cells(ty, init, text).map_err(|e| format!("`{name}`: {e}"))?;
        patina_link::start::encode_as(ty, &cells, part.in_cells(ty), &mut out)
            .map_err(|e| format!("`{name}`: {e}"))?;
    }
    Ok(out)
}

/// The element defaults of a part's collection vars (E9a): for a map var whose
/// values, or an optional var whose record, holds a struct field with a written
/// default somewhere inside it, the var's name and the starting record of the
/// records it holds (a map's `{ key, value }`, an optional's value), as postcard
/// bytes in the record's own layout. A migration that adds a field to those
/// records starts it there, so a field added with a default takes that default,
/// where it took its kind's zero [A4]. A var whose records have no default gets
/// none, so a mod without one declares what it did.
pub fn element_defaults(
    c: &UnitSig,
    part: &Part,
    prelude: &HostPrelude,
    text: Option<&patina_ir::text::TextForm>,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    if part.settings {
        return Ok(out);
    }
    for &i in &part.vars {
        let (name, ty, _) = part.member(c, i);
        let record = match ty {
            Ty::Map(kv) => Some(map_record(kv)),
            Ty::Opt(inner) if matches!(*inner, Ty::Struct(_)) => Some(*inner),
            // A list's items: the engine starts an added field of each there
            // [lang-core-2].
            Ty::List(item) if matches!(*item, Ty::Struct(_)) => Some(*item),
            _ => None,
        };
        if let Some(record) = record.filter(|r| has_default(*r, prelude)) {
            let mut bytes = Vec::new();
            record_bytes(record, prelude, text, &mut bytes)
                .map_err(|e| format!("`{name}`: {e}"))?;
            out.push((name.to_string(), bytes));
        }
        // The records of a list or a map deeper inside the var, each at its own
        // path (a list's items at the list's path, a map's at its `value`)
        // [lang-core-2].
        let mut deeper = Vec::new();
        nested_records(ty, name.to_string(), true, &mut deeper);
        for (path, record) in deeper {
            if !has_default(record, prelude) {
                continue;
            }
            let mut bytes = Vec::new();
            record_bytes(record, prelude, text, &mut bytes)
                .map_err(|e| format!("`{path}`: {e}"))?;
            out.push((path, bytes));
        }
    }
    Ok(out)
}

/// A map's row as the engine keeps it: the record `{ key, value }`.
fn map_record(kv: patina_sema::ty::Interned<(Ty, Ty)>) -> Ty {
    Ty::strukt(patina_sema::ty::StructTy {
        name: String::new(),
        fields: vec![("key".into(), kv.0), ("value".into(), kv.1)],
        unique: false,
        host: false,
    })
}

/// The records of the lists and maps inside a value of type `ty` at `path`, below
/// the var's own (`top`): a list's struct items at the list's path, a map's
/// `{ key, value }` at its path, what is inside a map's value at `path.value`, a
/// struct's fields at `path.field` [lang-core-2].
fn nested_records(ty: Ty, path: String, top: bool, out: &mut Vec<(String, Ty)>) {
    match ty {
        Ty::List(item) => {
            if !top && matches!(*item, Ty::Struct(_)) {
                out.push((path.clone(), *item));
            }
            nested_records(*item, path, false, out);
        }
        Ty::Map(kv) => {
            if !top {
                out.push((path.clone(), map_record(kv)));
            }
            nested_records(kv.1, format!("{path}.value"), false, out);
        }
        Ty::Struct(s) => {
            for (n, t) in &s.fields {
                if matches!(t, Ty::List(_) | Ty::Map(_) | Ty::Struct(_)) {
                    nested_records(*t, format!("{path}.{n}"), false, out);
                }
            }
        }
        _ => {}
    }
}

/// The mod's struct of type `ty`, when it is one.
fn struct_sig(ty: Ty, prelude: &HostPrelude) -> Option<&patina_sema::prelude::StructSig> {
    prelude.structs.iter().find(|s| s.ty == ty)
}

/// Whether a value of type `ty` holds a struct field with a written default.
fn has_default(ty: Ty, prelude: &HostPrelude) -> bool {
    let Ty::Struct(s) = ty else {
        return false;
    };
    struct_sig(ty, prelude).is_some_and(|sig| sig.defaults.iter().any(Option::is_some))
        || s.fields.iter().any(|(_, t)| has_default(*t, prelude))
}

/// The postcard bytes of a record of type `ty` at its start: each struct field at
/// its written default, else as its own type starts (a struct's own defaults
/// inside it), else at its kind's zero.
fn record_bytes(
    ty: Ty,
    prelude: &HostPrelude,
    text: Option<&patina_ir::text::TextForm>,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    match ty {
        Ty::Struct(s) => {
            let defaults = struct_sig(ty, prelude).map(|sig| sig.defaults.clone());
            for (i, (_, t)) in s.fields.iter().enumerate() {
                match defaults.as_ref().and_then(|d| d.get(i).cloned().flatten()) {
                    Some(c) => {
                        let cells = patina_link::start::cells(*t, &c, text)?;
                        patina_link::start::encode(*t, &cells, out)?;
                    }
                    None => record_bytes(*t, prelude, text, out)?,
                }
            }
        }
        other => zero_bytes(other, out),
    }
    Ok(())
}

/// The postcard bytes of the zero of a field of type `ty`, as the engine knows its
/// kind ([`field_kind`]): 0, false, the first case, empty text, none, no items.
fn zero_bytes(ty: Ty, out: &mut Vec<u8>) {
    match ty {
        Ty::Float
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate => out.extend_from_slice(&0f64.to_le_bytes()),
        Ty::Host(h) if h.repr.is_layout("point") => out.extend_from_slice(&[0; 24]),
        // A block's place: three varints of 0 [B6; areas].
        Ty::Host(h) if h.repr.is_layout("blockpos") => out.extend_from_slice(&[0; 3]),
        Ty::Struct(s) => {
            for (_, t) in &s.fields {
                zero_bytes(*t, out);
            }
        }
        // The first case, and its values' zeros.
        Ty::Payload(p) => {
            out.push(0);
            for (_, t) in p.cases.first().map(|(_, f)| f.as_slice()).unwrap_or(&[]) {
                zero_bytes(*t, out);
            }
        }
        // A player's id `{ hi, lo }`, a stack's `{ kind, count }`, an entity's
        // handle and id: two varints of 0.
        t if t.is_a_carrier() => out.extend_from_slice(&[0, 0]),
        Ty::Host(h) if h.repr.is_layout("stack") => out.extend_from_slice(&[0, 0]),
        // An int, a moment, a task, a placed thing, an amount, a bool, an enum's
        // first case, empty text, none, an empty list or map: one byte of 0.
        _ => out.push(0),
    }
}

/// A part's asset defaults as authored data (`(key: "test:brass_key")`): the host
/// resolves each by key when it builds the part (settings declarations §2).
pub fn default_data(
    c: &UnitSig,
    part: &Part,
    prelude: &HostPrelude,
    registries: &BTreeMap<String, String>,
) -> Option<String> {
    let mut fields = Vec::new();
    for &i in &part.vars {
        let (name, ty, init) = part.member(c, i);
        if let (Some(_), Const::Asset(key)) = (asset_registry(ty, prelude, registries), init) {
            fields.push(format!("{name}: \"{key}\""));
        }
        // One that may be missing, written [rung 13].
        if let (Ty::Opt(t), Const::Asset(key)) = (ty, init)
            && asset_registry(*t, prelude, registries).is_some()
        {
            fields.push(format!("{name}: Some(\"{key}\")"));
        }
        // A list of assets, each by key: the whole list (E21) [T3].
        if let (Some(_), Const::List(items)) = (
            ty.item()
                .and_then(|t| asset_registry(t, prelude, registries)),
            init,
        ) {
            let keys: Vec<String> = items
                .iter()
                .filter_map(|c| match c {
                    Const::Asset(key) => Some(format!("\"{key}\"")),
                    _ => None,
                })
                .collect();
            fields.push(format!("{name}: [{}]", keys.join(", ")));
        }
    }
    (!fields.is_empty()).then(|| format!("({})", fields.join(", ")))
}

/// A setting's metadata (`SettingMetaWire`): its tooltip and the control its type
/// picks.
fn setting_meta(c: &UnitSig, i: usize, input: &DeclInput<'_>) -> Value {
    let (prelude, registries) = (input.prelude, input.asset_registries);
    let s = &c.settings[i];
    // A component (the mod's or a dependency's) by its key, in its mod's namespace
    // (`base:zone`) [M1].
    let key_of = |name: &str| {
        let c = input
            .components
            .iter()
            .chain(input.foreign)
            .find(|c| c.is_attached() && c.name == name)?;
        let ns = input
            .prelude
            .key_ns(c.foreign.as_deref().unwrap_or(input.mod_id));
        Some(Value::str(format!("{ns}:{}", snake(name))))
    };
    let control = match s.ty {
        // A placed thing an editor picks in the viewport (`let hill: Zone`): the
        // engine's reference, to a placed thing in the same world carrying what the
        // type names (`Zone`, or a `with` list). The engine refuses code's despawn of
        // the thing while the setting points at it, and clears the setting when the
        // thing is destroyed (`on settings_changed(.cleared)`). It is not `required`:
        // the engine would fail every read of the settings while it is unset, and
        // only a read of this one fails, naming it [M1].
        _ if s.placed => {
            let mut with: Vec<Value> = Vec::new();
            let named = s.named.as_ref().map(|(n, _)| n.as_str());
            for name in named
                .into_iter()
                .chain(s.with.iter().map(|(n, _)| n.as_str()))
            {
                if let Some(key) = key_of(name)
                    && !with.contains(&key)
                {
                    with.push(key);
                }
            }
            Value::variant("Reference", Value::record([("with", Value::List(with))]))
        }
        // A picker of the registry's assets, in the inspector. `Prefab with Enemy`
        // names the mod's `Enemy`: the picker offers the prefabs that carry it, and
        // the engine refuses one that does not, at start-up (the setting's default)
        // and when the setting is changed. (From engine `29b90ac58`; before it the
        // engine checked the requirement against the wrong prefab.)
        t if asset_registry(t, prelude, registries).is_some() => {
            // A dependency's component (`Prefab with Zone`) is keyed in its mod's
            // namespace (`base:zone`) [M1].
            let with = s.with.iter().filter_map(|(name, _)| key_of(name)).collect();
            Value::variant("Asset", Value::record([("with", Value::List(with))]))
        }
        // How often, a second [T5]: the engine's `Rate(Plain)`.
        Ty::Rate => Value::variant(
            "Number",
            Value::record([
                ("range", Value::Option(None)),
                ("step", Value::Option(None)),
                ("quantity", Value::variant("Rate", Value::unit("Plain"))),
                ("display", Value::Option(Some(Box::new(Value::str("/s"))))),
            ]),
        ),
        Ty::Int | Ty::Float | Ty::Angle | Ty::Time | Ty::Distance => {
            let (quantity, display) = match s.ty {
                Ty::Angle => ("Angle", Some("deg")),
                Ty::Time => ("Time", Some("s")),
                Ty::Distance => ("Distance", Some("m")),
                _ => ("Plain", None),
            };
            // A range type's ends and notches, in canonical units [E6]: the engine
            // keeps every value inside them, and the inspector draws the slider.
            let (range, step) = match &s.range {
                Some(r) => {
                    let (lo, hi, step) = r.bounds();
                    (
                        Some(Box::new(Value::record([
                            ("lo", Value::F64(lo)),
                            ("hi", Value::F64(hi)),
                        ]))),
                        step.map(|v| Box::new(Value::F64(v))),
                    )
                }
                None => (None, None),
            };
            Value::variant(
                "Number",
                Value::record([
                    ("range", Value::Option(range)),
                    ("step", Value::Option(step)),
                    ("quantity", Value::unit(quantity)),
                    (
                        "display",
                        Value::Option(display.map(|d| Box::new(Value::str(d)))),
                    ),
                ]),
            )
        }
        Ty::Host(h) if h.repr == Repr::EntityName => Value::unit("ModelPart"),
        _ => Value::unit("FromKind"),
    };
    Value::record([
        (
            "tooltip",
            Value::Option(s.tooltip.clone().map(|t| Box::new(Value::str(t)))),
        ),
        ("required", Value::Bool(false)),
        ("control", control),
    ])
}

/// What the declarations say about one system.
#[derive(Clone, Debug)]
pub struct SystemDecl {
    pub name: String,
    pub read_set: Vec<u64>,
    pub write_set: Vec<u64>,
    /// Components it reads.
    pub components: Vec<u64>,
    /// Components it writes (of those it reads).
    pub writes: Vec<u64>,
}

/// A declared handler system (`ScriptDecls.handlers`): the engine fills its inbox
/// with the events of these kinds (script-host-access §1.1, as built).
#[derive(Clone, Debug)]
pub struct HandlerDecl {
    pub system: String,
    /// Entity-event kinds, as the entity interface's `event-kinds` bits (past 32
    /// since base-lib-4's E16: crafted, block-placed, block-broken).
    pub entity_kinds: u64,
    /// Host-event kinds, as `HostEvent` variant bits (the mod's script events): bits
    /// 0 to 63 on an engine with `host_kinds_wide` (a trait's event is bit 32), 0 to
    /// 31 before it.
    pub host_kinds: u64,
    /// What the system hears beyond its kinds (`ScriptDecls.handler_scopes`,
    /// declarations v15). Without one the engine scopes by ownership: every script
    /// event of the mod, and entity events about entities carrying any of its
    /// components.
    pub scope: Option<HandlerScope>,
}

/// One system's `HandlerScopeDecl`: exactly what it hears.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HandlerScope {
    /// Script events, by full key (`<mod>:<component>.<event>`).
    pub script_events: Vec<String>,
    /// Entity-event kinds, each for the entities carrying one component: the
    /// component's logical name and the kinds' bits (the engine's `u64`). Every kind
    /// the system declares must be in one of these, or the engine never delivers it.
    pub entity: Vec<(String, u64)>,
    /// Item scopes (`ScriptDecls.item_scopes`, items-1): each item component's full
    /// key and the equip kinds' bits; the system hears the activity of the stacks
    /// of kinds carrying it, whoever holds them.
    pub items: Vec<(String, u64)>,
}

/// A part's renamed enum cases, as the engine's `variants_were` rows: the place of
/// each enum value the part's fields hold, a case's old name, and its name now
/// [O5; versioning-1]. Empty for a mod that renames no case.
pub fn part_variants_were(
    c: &UnitSig,
    part: &Part,
    prelude: &HostPrelude,
) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    if prelude.case_were.is_empty() {
        return out;
    }
    for &i in &part.vars {
        let (name, ty, _) = part.member(c, i);
        variants_were_at(ty, name, prelude, &mut out, 0);
    }
    out
}

/// [`part_variants_were`] for a value of type `ty` at `path`, as the engine names a
/// place: `a.b` for a record's field, `a.Case.b` for a case's value; a list's item
/// and an optional's value keep their path, and a map is its `{ key, value }` rows.
fn variants_were_at(
    ty: Ty,
    path: &str,
    prelude: &HostPrelude,
    out: &mut Vec<(String, String, String)>,
    depth: u32,
) {
    if depth > 16 {
        return;
    }
    let renamed = |name: &str, out: &mut Vec<(String, String, String)>| {
        for (e, case, olds) in &prelude.case_were {
            if e == name {
                for old in olds {
                    out.push((path.to_string(), old.clone(), case.clone()));
                }
            }
        }
    };
    match ty {
        Ty::Enum(e) => renamed(&prelude.enums[e as usize].name, out),
        Ty::Payload(p) => {
            renamed(&p.name, out);
            for (case, fields) in &p.cases {
                for (f, t) in fields {
                    variants_were_at(*t, &format!("{path}.{case}.{f}"), prelude, out, depth + 1);
                }
            }
        }
        Ty::Struct(s) => {
            for (f, t) in &s.fields {
                variants_were_at(*t, &format!("{path}.{f}"), prelude, out, depth + 1);
            }
        }
        Ty::Opt(t) | Ty::List(t) => variants_were_at(*t, path, prelude, out, depth + 1),
        Ty::Map(kv) => {
            variants_were_at(kv.0, &format!("{path}.key"), prelude, out, depth + 1);
            variants_were_at(kv.1, &format!("{path}.value"), prelude, out, depth + 1);
        }
        _ => {}
    }
}

/// Where entity-event kinds start in a `HandlerDecl.kinds` mask (the engine's
/// `ENTITY_KINDS_SHIFT`): host-event kinds take the bits below. 64 on an engine
/// with `host_kinds_wide` (declarations v17, host kinds 0 to 63), 32 before it.
pub const ENTITY_KINDS_SHIFT_WIDE: u32 = 64;
/// [`ENTITY_KINDS_SHIFT_WIDE`] on an engine without `host_kinds_wide`.
pub const ENTITY_KINDS_SHIFT_NARROW: u32 = 32;

/// Where `bundle`'s engine starts entity-event kinds in a handler's mask.
pub fn entity_kinds_shift(bundle: &HostBundle) -> u32 {
    match bundle.description.features.get("host_kinds_wide") {
        Some(true) => ENTITY_KINDS_SHIFT_WIDE,
        _ => ENTITY_KINDS_SHIFT_NARROW,
    }
}

/// One wait site, as `WaitSite` is encoded: in `tasks.sites` and in a task
/// hook's `sites`.
fn wait_site(w: &patina_ir::lower::WaitSite) -> Value {
    Value::record([
        ("function", Value::Uint(u64::from(w.function))),
        ("site", Value::Uint(u64::from(w.site))),
        ("layout", Value::Uint(w.layout)),
        // The engine names a resumed task by its function (D54).
        ("name", Value::str(w.function_name.clone())),
        ("line", Value::Uint(u64::from(w.line))),
    ])
}

/// One brain hook (`ScriptDecls.brain_hooks`): the name a brain file gives it,
/// its shape and its function; a task's resume and stop [H2, H4].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrainHookRow {
    pub name: String,
    pub shape: patina_sema::brains::SlotShape,
    pub function: u64,
    pub resume: Option<u64>,
    pub stop: Option<u64>,
    /// The type id of the engine component its component compiles into (the
    /// base part), which an archetype must have for the engine to link the hook
    /// (engine final list D15); 0 for a hook on no component.
    pub component: u64,
    /// For a task: every wait its frames may be at in this code, the ones `fit`
    /// accepts, so a code reload keeps a waiting task only where the new code
    /// has its waits (engine final list D13). Empty for any other shape.
    pub sites: Vec<patina_ir::lower::WaitSite>,
}

pub struct DeclInput<'a> {
    /// How the mod's text is made for each reader: a text var's starting value is
    /// its message [C11; screens-text-1].
    pub text: Option<&'a patina_ir::text::TextForm>,
    /// The mod's brain hooks [H2].
    pub brain_hooks: &'a [BrainHookRow],
    /// The mod's code calls the engine's brain interface (`follow-path`): its
    /// systems and functions run with the `Ai` domain too.
    pub brains: bool,
    pub mod_id: &'a str,
    pub components: &'a [UnitSig],
    /// The dependencies' `pub` components the mod names: a `Prefab with Zone`
    /// setting's requirement is keyed in its mod's namespace [M1].
    pub foreign: &'a [UnitSig],
    pub prelude: &'a HostPrelude,
    pub systems: &'a [SystemDecl],
    /// The client side's systems: client code's frame system [P6; rung 14].
    pub client_systems: &'a [SystemDecl],
    pub handlers: &'a [HandlerDecl],
    /// Each part's persist version, by part local id.
    pub persist: &'a dyn Fn(&str) -> u16,
    /// The parts whose version is a development draft, by local id
    /// (`ModDeclarations.drafts`; D09, the engine's E1).
    pub drafts: &'a [String],
    /// `[permissions] uses`.
    pub uses: &'a [String],
    /// The nodes and limits the mod's `mod.toml` declares [TIER-2 A2].
    pub declared: &'a crate::package::Declared,
    /// The mod's amount types, by index.
    pub amounts: &'a [String],
    /// The amount types of `amounts` that are a dependency's, by index, each with
    /// its mod [X4; rung 13].
    pub amount_owners: &'a [(usize, String)],
    /// Each asset type's registry, from the host description.
    pub asset_registries: &'a BTreeMap<String, String>,
    /// The system that resumes the mod's paused calls, if it has any.
    pub task_system: Option<&'a str>,
    /// Where the mod's code waits [M4].
    pub wait_sites: &'a [patina_ir::lower::WaitSite],
    /// Each part with an upgrade, the function that upgrades it, and whether it
    /// reads an enum, so reads `ScalarWire::Variant` (the engine's E2) [O5;
    /// versioning-2].
    pub upgrades: &'a [(String, u64, bool)],
    /// The functions the engine may call (`CallDecls.functions`): its upgrades and
    /// predicted handlers.
    pub functions: &'a [FunctionDecl],
    /// What the mod's components offer for traits (`CallDecls.offers`) [X3].
    pub offers: &'a [OfferDecl],
    /// What the mod has to do with each trait other mods can name.
    pub traits: &'a [TraitDecl],
    /// The trait functions the mod's code calls on things other mods may offer,
    /// by id (`CallRef::Method`): every system and every offered function of the
    /// mod may reach them, so the host stages what their offerers read [X3].
    pub method_calls: &'a [u64],
    /// The dependencies' functions the mod's code calls by component, each by its
    /// id, name and signature (`CallRef::Function`, and `CallDecls.uses`): reached
    /// as [`Self::method_calls`] are [X4; rung 13].
    pub function_calls: &'a [(u64, String, u64)],
    /// The predicted handlers (`ScriptDecls.predicted_handlers`) [P2].
    pub predicted: &'a [PredictedDecl],
    /// The components (snake case) whose settings part reaches the players'
    /// machines: those a predicted handler reaches [P3].
    pub replicated_settings: &'a [String],
    /// The mod's motion kinds (`ScriptDecls.motion_kinds`): each name and its
    /// step function's id [P4].
    pub motion_kinds: &'a [(String, u64)],
    /// The requests clients may send (`ScriptDecls.requests`) [A7].
    pub requests: &'a [RequestDecl],
    /// The events whose raises players' machines hear too
    /// (`ScriptDecls.synced_events`): each `<component>.<event>` and who hears it
    /// (0 everyone who can see the entity, 1 its owner) [C9].
    pub synced_events: &'a [(String, u8)],
    /// The mod's timers (`ScriptDecls.entity_timers`) [T5].
    pub timers: &'a [TimerDecl],
    /// The system that runs the due ones (`ScriptDecls.timer_system`), if the mod
    /// has any.
    pub timer_system: Option<&'a str>,
    /// The mod's block timers (`ScriptDecls.block_timers`) [B4].
    pub block_timers: &'a [BlockTimerDecl],
    /// The mod's block types with settings, each by its key and its index among
    /// the holders: their kind settings (`ScriptDecls.kind_settings`) [B1].
    pub block_kinds: &'a [(String, usize)],
    /// The block types with a catch-up handler, by key [B5].
    pub block_catch_ups: &'a [String],
    /// The components with a catch-up handler, by their base part's key
    /// (`ScriptDecls.component_catch_ups`) [B5; catchup-countdown].
    pub component_catch_ups: &'a [String],
    /// The block events each type is heard for: its key and the kinds' bits (8,
    /// used) [B1].
    pub block_events: &'a [(String, u8)],
    /// The payload shapes the mod was built against, each its payload's id and its
    /// shape's hash ([`payload_claims`]; declarations v16, the engine's D07).
    pub payloads: &'a [(String, String)],
}

/// The payload shapes a mod was built against (declarations v16, the engine's D07):
/// each `track` payload whose bytes cross a function the module imports (the
/// contract's `sites`), or a resource one of its systems reads (`host.json`'s
/// `resources`), with its shape's hash in this contract. These are the payloads the
/// mod's code encodes or decodes. An engine whose shape of one differs refuses the
/// mod at load, naming the payload, instead of misreading its bytes; a payload the
/// mod never touches is not claimed, so a change to it refuses no mod. By id.
pub fn payload_claims(
    bundle: &HostBundle,
    imports: &[patina_ir::Import],
    systems: &[&SystemDecl],
) -> Vec<(String, String)> {
    let imported = |iface: &str, func: &str| {
        imports
            .iter()
            .any(|i| i.name == func && i.module.split('@').next() == Some(iface))
    };
    let mut claimed: std::collections::BTreeSet<&str> = bundle
        .schemas
        .payloads
        .iter()
        .filter(|(_, def)| def.hash.is_some() && def.site_functions().any(|(i, f)| imported(i, f)))
        .map(|(id, _)| id.as_str())
        .collect();
    let read: std::collections::BTreeSet<u64> = systems
        .iter()
        .flat_map(|s| s.read_set.iter().copied())
        .collect();
    for r in bundle.description.resources.values() {
        if read.contains(&r.type_id) {
            claimed.insert(r.payload.as_str());
        }
    }
    claimed
        .into_iter()
        .filter_map(|id| {
            let hash = bundle.schemas.payloads.get(id)?.hash.clone()?;
            Some((id.to_string(), hash))
        })
        .collect()
}

/// One block timer, as the engine runs it (`BlockTimerDecl`) [B4].
pub struct BlockTimerDecl {
    /// Its name within the mod (`Nightbloom.every ~grow_time`).
    pub name: String,
    /// Its block type's key.
    pub block_type: String,
    pub form: patina_sema::items::BlockTimer,
    /// The block's settings' names, by index: what an interval that follows a
    /// setting names [blocks-1b].
    pub settings: Vec<String>,
}

/// A block timer's form (`TimerFormWire`): in seconds (0 to 3) when every interval
/// is, in ticks (4 to 7) when every interval is, else with each interval its own
/// (8 to 11, `IntervalWire`): a time, a count of ticks, or a setting times a
/// number [blocks-1 E4, E5].
fn timer_form(t: patina_sema::items::BlockTimer, settings: &[String]) -> Value {
    use patina_sema::items::{BlockTimer as T, Interval as I};
    let f = |bits: u64| Value::F32(f64::from_bits(bits) as f32);
    let intervals = t.intervals();
    if let Some(secs) = intervals
        .iter()
        .map(|i| match i {
            I::Secs(x) => Some(*x),
            _ => None,
        })
        .collect::<Option<Vec<u64>>>()
    {
        return match t {
            T::Exact(_) => Value::variant("Exact", Value::record([("every_secs", f(secs[0]))])),
            T::Memoryless(_) => {
                Value::variant("Memoryless", Value::record([("mean_secs", f(secs[0]))]))
            }
            T::Chance { chance, .. } => Value::variant(
                "Chance",
                Value::record([("step_secs", f(secs[0])), ("chance", f(chance))]),
            ),
            T::Range(..) => Value::variant(
                "Range",
                Value::record([("min_secs", f(secs[0])), ("max_secs", f(secs[1]))]),
            ),
        };
    }
    if let Some(ticks) = intervals
        .iter()
        .map(|i| match i {
            I::Ticks(n) => Some(u64::from(*n)),
            _ => None,
        })
        .collect::<Option<Vec<u64>>>()
    {
        let n = |k: usize| Value::Uint(ticks[k]);
        return match t {
            T::Exact(_) => Value::variant("ExactTicks", Value::record([("every", n(0))])),
            T::Memoryless(_) => Value::variant("MemorylessTicks", Value::record([("mean", n(0))])),
            T::Chance { chance, .. } => Value::variant(
                "ChanceTicks",
                Value::record([("step", n(0)), ("chance", f(chance))]),
            ),
            T::Range(..) => {
                Value::variant("RangeTicks", Value::record([("min", n(0)), ("max", n(1))]))
            }
        };
    }
    let i = |x: I| match x {
        I::Secs(s) => Value::variant("Secs", f(s)),
        I::Ticks(n) => Value::variant("Ticks", Value::Uint(u64::from(n))),
        I::Setting {
            setting,
            scale,
            ticks,
            ..
        } => Value::variant(
            if ticks { "SettingTicks" } else { "SettingSecs" },
            Value::record([
                (
                    "name",
                    Value::str(
                        settings
                            .get(usize::from(setting))
                            .cloned()
                            .unwrap_or_default(),
                    ),
                ),
                ("scale", f(scale)),
            ]),
        ),
    };
    match t {
        T::Exact(x) => Value::variant("ExactIn", Value::record([("every", i(x))])),
        T::Memoryless(x) => Value::variant("MemorylessIn", Value::record([("mean", i(x))])),
        T::Chance { step, chance } => Value::variant(
            "ChanceIn",
            Value::record([("step", i(step)), ("chance", f(chance))]),
        ),
        T::Range(lo, hi) => {
            Value::variant("RangeIn", Value::record([("min", i(lo)), ("max", i(hi))]))
        }
    }
}

/// A request clients may send to a component (`RequestDecl`) [A7]: at the
/// engine's default rate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestDecl {
    /// The component's base part, by local id.
    pub component: String,
    pub name: String,
    /// The most bytes its values take, in either form.
    pub max_bytes: u32,
}

/// One `on every` of a component, as the engine is told it (`EntityTimerDecl`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimerDecl {
    /// Its number in the mod: a timer keeps its time across a reload while this
    /// stays the same.
    pub id: u32,
    /// The component's key (`<mod>:<component>`).
    pub component: String,
    /// What a problem and a cost row call it.
    pub name: String,
    /// The line it is written on.
    pub line: u32,
}

/// What a mod has to do with a trait other mods can name (`TraitDecl` in the
/// declarations): its key (`<trait's mod>::<Trait>`), the id of the shape of the
/// trait the mod was built against, and the mod's part in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraitDecl {
    pub key: String,
    pub shape: u64,
    pub role: TraitRole,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TraitRole {
    /// The mod declares the trait.
    Declares,
    /// This component of the mod (by its type id) offers it.
    Offers(u64),
    /// The mod asks for what offers it, or calls through it.
    Uses,
}

/// A trait function a component offers (`CallDecls.offers`): calls of `method` on
/// an entity's `component` run `function`, one of the mod's declared functions.
pub struct OfferDecl {
    /// The offering component's type id (its base part's).
    pub component: u64,
    /// The trait function's id, the same in every mod.
    pub method: u64,
    pub function: u64,
}

/// A function the engine may call.
pub struct FunctionDecl {
    pub id: u64,
    /// `<mod>::<name>`.
    pub name: String,
    /// A hash of what it takes and gives, for a function another mod's call
    /// reaches; 0 for one only the engine calls.
    pub signature: u64,
    /// The components it reads and writes.
    pub reads: Vec<u64>,
    pub writes: Vec<u64>,
    /// Safe in predicted code (a predicted handler is).
    pub predicted: bool,
    /// The other mods that may call it (`FunctionDecl::callers`, declarations v18):
    /// none, any dependent; an empty list, its own mod alone (`internal fn`).
    pub callers: Option<Vec<String>>,
    /// The platform domains it runs with ([`domains`]).
    pub domains: FnDomains,
}

/// The platform domains a function the engine or another mod calls runs with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FnDomains {
    /// None: a function the engine calls compute-only (an upgrade, a motion's
    /// step), which reaches nothing through the host.
    None,
    /// A system's domains, to read only: a function that computes only but may
    /// look at the world (a `Script` a data entry names [Q1], a creature's score,
    /// condition or target hook [H3]), and the calls of the mod's own code.
    Read,
    /// The domains a system of the mod has: a predicted handler, whose
    /// `server { }` blocks have an ordinary handler's powers, a function another
    /// mod calls, a creature's task.
    System,
}

/// The platform domains the mod's code runs with (`DomainAccess`), for a system and
/// for a function the engine calls: one definition, so a server block can reach
/// what an ordinary handler reaches.
///
/// `brains`: the mod's code tells an entity's brain something (the path
/// follower), which is the engine's `Ai` domain; a mod that does not declares the
/// one domain it always did. `write`: each domain is written as well as read.
fn domains(brains: bool) -> Value {
    domains_to(brains, true)
}

/// [`domains`], written too or read only.
fn domains_to(brains: bool, write: bool) -> Value {
    let domain = |name: &str| {
        Value::record([
            ("domain", Value::unit(name)),
            ("read", Value::Bool(true)),
            ("write", Value::Bool(write)),
        ])
    };
    let mut all = vec![domain("Entity")];
    if brains {
        all.push(domain("Ai"));
    }
    Value::list(all)
}

/// A predicted handler, as the engine registers it.
pub struct PredictedDecl {
    pub function: u64,
    /// The part on the presser's body that says the handler applies: a replicated
    /// part of its component (local id).
    pub target: String,
    pub release: bool,
    /// It hears the end of a motion its component's predicted code started.
    pub motion_ended: bool,
    /// The input action's key.
    pub action: String,
    /// The synced parts it may write (local ids).
    pub writes: Vec<String>,
    /// `FrostStaff.on press(@game:cast)`.
    pub name: String,
    /// An item's handler: `target` is its item component's key, and the handler
    /// runs for each of the presser's active items carrying it [items-1, I-E5].
    pub item: bool,
}

/// The data files declaring the mod's amount types (`data/amount_kinds/coins.ron`
/// for `pub amount Coins`): the host knows a kind from its data. Its key is in the
/// mod's key namespace `key_ns` (`base:coins` for `base-items`), as all its data is
/// [K1]; its name is a message of the mod's own catalog (`base-items.amount.coins`).
pub fn amount_kind_files(key_ns: &str, mod_id: &str, amounts: &[String]) -> Vec<(String, String)> {
    amounts
        .iter()
        .map(|a| {
            let s = snake(a);
            (
                format!("data/amount_kinds/{s}.ron"),
                format!(
                    "// Generated by patina from `pub amount {a}`: the conserved amount's kind.\nAmountKind(id: \"{key_ns}:{s}\", name: \"{mod_id}.amount.{s}\")\n"
                ),
            )
        })
        .collect()
}

/// The part of a component a block needs that its cell keeps: the part of its vars
/// (one audience: the checker holds it), none when it has no vars [B3; blocks-1b].
/// Its coins are not in it (they are in the engine's cells on the block, nothing
/// of them in the record), and a map of items or coins is last: the record's
/// schema declares the maps' rows as one opaque field, which the engine takes only
/// last [B3].
pub fn held_part(c: &UnitSig) -> Option<Part> {
    let kept = |i: &usize| !matches!(c.vars[*i].ty, Ty::Conserved(_));
    let mut part = parts(c)
        .into_iter()
        .find(|p| !p.settings && p.vars.iter().any(kept))?;
    let (rows, mut plain): (Vec<usize>, Vec<usize>) = part
        .vars
        .iter()
        .copied()
        .filter(kept)
        .partition(|&i| patina_sema::blocks::held_in_cells(c.vars[i].ty));
    plain.extend(rows);
    part.vars = plain;
    Some(part)
}

/// Whether a component a block needs keeps anything in the engine's item cells on
/// the block: coins, or a map of items or coins [B3].
pub fn holds_cells(c: &UnitSig) -> bool {
    c.vars
        .iter()
        .any(|v| patina_sema::blocks::held_in_cells(v.ty))
}

/// Whether the held part is the component's own part as it is (no coins left out,
/// nothing moved last): then its codecs are that part's.
pub fn held_part_is_own(c: &UnitSig, part: &Part) -> bool {
    parts(c)
        .iter()
        .any(|p| p.local_id == part.local_id && p.vars == part.vars)
}

/// The block component a component the mod's blocks need is kept in, by the part's
/// key (`game:sign_text--public`).
pub fn held_key(key_ns: &str, part: &Part) -> String {
    part.key(key_ns)
}

/// The engine's declaration of each component the mod's blocks need, kept on their
/// cells (`data/block_components/<part>.ron`, the engine's `manifold:block_component`)
/// [B3; blocks-1b]: its vars as the part's codec writes them, at the part's persist
/// version, sent with the chunk when they are `sync`, on the cells of the blocks that
/// need it, at most 64 KB a record, brought back by an editor's revert unless it
/// keeps items or coins (`undo`).
pub fn block_component_files(
    key_ns: &str,
    components: &[UnitSig],
    persist: &dyn Fn(&str) -> u16,
) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for c in components
        .iter()
        .filter(|c| c.is_attached() && c.foreign.is_none())
    {
        let blocks: Vec<&str> = components
            .iter()
            .filter(|b| b.is_block() && b.needs.iter().any(|n| n.component == c.name))
            .filter_map(|b| b.block()?.def.as_ref().map(|d| d.key.as_str()))
            .collect();
        if blocks.is_empty() {
            continue;
        }
        let Some(part) = held_part(c) else { continue };
        let mut schema: Vec<String> = part
            .vars
            .iter()
            .filter_map(|&i| {
                let v = &c.vars[i];
                let kind = patina_sema::blocks::block_schema_kind(v.ty)?;
                Some(format!("        (name: \"{}\", kind: {kind}),\n", v.name))
            })
            .collect();
        // The rows of its maps of items or coins, last and opaque to the engine,
        // named after the first: each entry's value is in a cell of its own [B3].
        if let Some(&first) = part
            .vars
            .iter()
            .find(|&&i| patina_sema::blocks::held_in_cells(c.vars[i].ty))
        {
            schema.push(format!(
                "        (name: \"{}\", kind: Opaque),\n",
                c.vars[first].name
            ));
        }
        let replicate = match part.audience {
            Audience::Server => "None",
            _ => "ToAll",
        };
        // A `sync(viewers)` record reaches the players with a screen open on its
        // cell [C4]; the rest, everyone with its chunk.
        let audience = match part.audience {
            Audience::Viewers => "Viewers",
            _ => "Public",
        };
        // What an editor's revert brings back with the block: the record of a
        // component that keeps only values, as the engine's default does; never
        // that of one keeping items or coins, whose cells the engine keeps out of
        // undo as it keeps every container's contents, so a revert can't bring back
        // rows whose items have dropped [B3].
        let undo = if holds_cells(c) { "Exclude" } else { "Include" };
        let needing: Vec<String> = components
            .iter()
            .filter(|b| b.is_block() && b.needs.iter().any(|n| n.component == c.name))
            .map(|b| format!("`{}`", b.name))
            .collect();
        out.push((
            format!("data/block_components/{}.ron", part.local_id),
            format!(
                "// Generated by patina from `{}`, kept on the cells of the blocks that need it ({}).\nBlockComponent(\n    id: \"{}\",\n    codec: Dynamic,\n    schema: [\n{}    ],\n    persist: {},\n    audience: {audience},\n    replicate: {replicate},\n    applies_to: \"{}\",\n    max_bytes: 65536,\n    undo: {undo},\n)\n",
                c.name,
                needing.join(", "),
                held_key(key_ns, &part),
                schema.concat(),
                persist(&part.local_id),
                blocks.join(" | "),
            ),
        ));
    }
    out
}

/// `ScriptDecls`' fields, with the handler scopes and the timers when the engine
/// has them (its declarations end with them, in this order).
fn script_fields(
    mut fields: Vec<(&'static str, Value)>,
    scopes: Option<Value>,
    timers: Option<(Value, Value)>,
    item_scopes: Option<Value>,
    component_catch_ups: Option<Value>,
) -> Vec<(&'static str, Value)> {
    if let Some(scopes) = scopes {
        fields.push(("handler_scopes", scopes));
    }
    if let Some((timers, system)) = timers {
        fields.push(("entity_timers", timers));
        fields.push(("timer_system", system));
    }
    if let Some(items) = item_scopes {
        fields.push(("item_scopes", items));
    }
    if let Some(catch_ups) = component_catch_ups {
        fields.push(("component_catch_ups", catch_ups));
    }
    fields
}

/// The mod's `ModDeclarations`, encoded at the host's envelope version.
pub fn encode(bundle: &HostBundle, input: &DeclInput<'_>) -> Result<Vec<u8>, String> {
    let def = bundle
        .schemas
        .payloads
        .get("mod-declarations")
        .ok_or("the host contract has no mod-declarations payload")?;
    let version = def
        .envelope
        .ok_or("mod-declarations is not an envelope payload")?;
    let start_version = bundle
        .schemas
        .payloads
        .get("start-context")
        .and_then(|p| p.envelope)
        .unwrap_or(1);

    let mut components = Vec::new();
    let mut part_decls = Vec::new();
    let mut roles = Vec::new();
    let setting_words = component_words(bundle);
    for c in input.components {
        for p in parts(c) {
            let schema: Vec<Value> =
                part_schema(c, &p, input.prelude, input.asset_registries, setting_words)
                    .into_iter()
                    .map(|(name, kind)| Value::record([("name", Value::str(name)), ("kind", kind)]))
                    .collect();
            let replication = if client_vars_part(c, &p) {
                Value::unit("ClientOnly")
            } else {
                match part_replicates(c, &p, input.replicated_settings) {
                    false => Value::unit("ServerOnly"),
                    true => Value::variant(
                        "Replicated",
                        Value::record([("mode", Value::unit("OnChange"))]),
                    ),
                }
            };
            let settings = if p.settings {
                Value::some(Value::record([
                    ("settings_only", Value::Bool(true)),
                    ("settings_of", Value::some(Value::str(snake(&c.name)))),
                    (
                        "entries",
                        Value::list(p.vars.iter().map(|&i| {
                            Value::record([
                                (
                                    "path",
                                    Value::list([Value::variant("Field", Value::Uint(i as u64))]),
                                ),
                                ("meta", setting_meta(c, i, input)),
                            ])
                        })),
                    ),
                ]))
            } else {
                Value::Option(None)
            };
            components.push(Value::record([
                ("local_id", Value::str(p.local_id.clone())),
                ("schema", Value::List(schema)),
                ("replication", replication),
                (
                    "default",
                    Value::some(Value::Bytes(default_bytes(
                        c,
                        &p,
                        input.prelude,
                        input.asset_registries,
                        input.text,
                        setting_words,
                    )?)),
                ),
                ("opaque", Value::Bool(false)),
                ("settings", settings),
                (
                    "element_defaults",
                    Value::list(
                        element_defaults(c, &p, input.prelude, input.text)?
                            .into_iter()
                            .map(|(path, bytes)| {
                                Value::record([
                                    ("path", Value::str(path)),
                                    ("value", Value::Bytes(bytes)),
                                ])
                            }),
                    ),
                ),
                (
                    "default_data",
                    Value::Option(
                        default_data(c, &p, input.prelude, input.asset_registries)
                            .map(|d| Box::new(Value::str(d))),
                    ),
                ),
                (
                    "persist",
                    Value::some(Value::record([
                        (
                            "version",
                            Value::Uint(u64::from((input.persist)(&p.local_id))),
                        ),
                        // A var's old names, newest first (`was`) [O5], and a
                        // setting's in the settings part, so a placed thing's saved
                        // value carries over [A1; the owner's decision, 2026-12-05].
                        (
                            "was",
                            Value::list(
                                p.vars
                                    .iter()
                                    .map(|&i| {
                                        if p.settings {
                                            (&c.settings[i].name, &c.settings[i].was)
                                        } else {
                                            (&c.vars[i].name, &c.vars[i].was)
                                        }
                                    })
                                    .filter(|(_, was)| !was.is_empty())
                                    .map(|(name, was)| {
                                        Value::record([
                                            ("path", Value::str(name.clone())),
                                            (
                                                "names",
                                                Value::list(
                                                    was.iter().map(|w| Value::str(w.clone())),
                                                ),
                                            ),
                                        ])
                                    }),
                            ),
                        ),
                        // A renamed enum case's old names, at each place the
                        // part holds the enum [O5; versioning-1].
                        (
                            "variants_were",
                            Value::list(part_variants_were(c, &p, input.prelude).into_iter().map(
                                |(field, was, now)| {
                                    Value::record([
                                        ("field", Value::str(field)),
                                        ("was", Value::str(was)),
                                        ("now", Value::str(now)),
                                    ])
                                },
                            )),
                        ),
                        ("upgrade", Value::Bool(c.upgrade.is_some() && !p.settings)),
                    ])),
                ),
            ]));
            // A moment setting (`let opens: Moment? = none`): the editor shows and
            // takes a date and time [A8; lang-core-3].
            if p.settings {
                for &i in &p.vars {
                    let s = &c.settings[i];
                    if matches!(s.ty, Ty::Moment) || s.ty == Ty::opt(Ty::Moment) {
                        roles.push(Value::record([
                            ("component", Value::str(p.local_id.clone())),
                            ("field", Value::str(s.name.clone())),
                            ("role", Value::unit("Moment")),
                        ]));
                    }
                    // A text setting is the engine's message when the engine keys
                    // the words data writes for it, so a screen shows it in its
                    // reader's language [data-text-keys E2].
                    if setting_words && s.ty == Ty::Text {
                        roles.push(Value::record([
                            ("component", Value::str(p.local_id.clone())),
                            ("field", Value::str(s.name.clone())),
                            ("role", Value::unit("Text")),
                        ]));
                    }
                }
            }
            // A player or a moment anywhere in a var: the role at its path
            // (`listings.value.seller`), so the engine reads it for what it is.
            if !p.settings {
                for &i in &p.vars {
                    let mut found = Vec::new();
                    role_paths(c.vars[i].ty, c.vars[i].name.clone(), &mut found);
                    for (path, role) in found {
                        roles.push(Value::record([
                            ("component", Value::str(p.local_id.clone())),
                            ("field", Value::str(path)),
                            ("role", Value::unit(role)),
                        ]));
                    }
                }
            }
            // An amount var's field mirrors its cell (script-host-access §1.6).
            if !p.settings {
                for &i in &p.vars {
                    if let Ty::Conserved(a) = c.vars[i].ty {
                        let owner = input
                            .amount_owners
                            .iter()
                            .find(|(at, _)| *at == a as usize)
                            .map_or(input.mod_id, |(_, m)| m.as_str());
                        let owner = input.prelude.key_ns(owner);
                        let kind = input
                            .amounts
                            .get(a as usize)
                            .map(|n| format!("{owner}:{}", snake(n)))
                            .unwrap_or_default();
                        roles.push(Value::record([
                            ("component", Value::str(p.local_id.clone())),
                            ("field", Value::str(c.vars[i].name.clone())),
                            ("role", Value::variant("Amount", Value::str(kind))),
                        ]));
                    }
                }
            }
            // Every part is declared, the settings part with its settings' names:
            // `--` in a key is kept for the parts a script component declares.
            part_decls.push(Value::record([
                ("component", Value::str(p.local_id.clone())),
                ("logical", Value::str(snake(&c.name))),
                (
                    "vars",
                    Value::list(p.vars.iter().map(|&i| Value::str(p.member(c, i).0))),
                ),
            ]));
        }
    }
    let system = |s: &SystemDecl, schedule: &str| {
        let ids = |v: &[u64]| Value::list(v.iter().map(|x| Value::Uint(*x)));
        Value::record([
            ("name", Value::str(s.name.clone())),
            ("schedule", Value::unit(schedule)),
            ("read_set", ids(&s.read_set)),
            ("write_set", ids(&s.write_set)),
            ("read_components", ids(&s.components)),
            ("write_components", ids(&s.writes)),
            // Brains' domains are the server tick's.
            (
                "domains",
                if schedule == "ServerTick" {
                    domains(input.brains)
                } else {
                    Value::List(vec![])
                },
            ),
        ])
    };
    let client_systems: Vec<Value> = input
        .client_systems
        .iter()
        // A `sync` event comes in a client tick, around its walk [C9]; every
        // other client system draws in a frame.
        .map(|s| {
            let schedule = if s.name == crate::client::SYSTEM_SYNCED
                || s.name == crate::client::SYSTEM_INPUT
            {
                "ClientTick"
            } else {
                "ClientFrame"
            };
            system(s, schedule)
        })
        .collect();
    let systems: Vec<Value> = input
        .systems
        .iter()
        .map(|s| {
            let ids = |v: &[u64]| Value::list(v.iter().map(|x| Value::Uint(*x)));
            Value::record([
                ("name", Value::str(s.name.clone())),
                ("schedule", Value::unit("ServerTick")),
                ("read_set", ids(&s.read_set)),
                ("write_set", ids(&s.write_set)),
                ("read_components", ids(&s.components)),
                ("write_components", ids(&s.writes)),
                ("domains", domains(input.brains)),
            ])
        })
        .collect();
    // The mask: host kinds below the engine's shift, entity kinds from it. A host
    // bit at or past the shift would read as an entity kind, so it is refused.
    let shift = entity_kinds_shift(bundle);
    if let Some(h) = input
        .handlers
        .iter()
        .find(|h| u128::from(h.host_kinds) >> shift != 0)
    {
        return Err(format!(
            "`{}` hears a host event past bit {}, which this engine's handler mask doesn't have (`host_kinds_wide` widens it to 64)",
            h.system,
            shift - 1
        ));
    }
    let handlers: Vec<Value> = input
        .handlers
        .iter()
        .map(|h| {
            Value::record([
                ("system", Value::str(h.system.clone())),
                ("kinds", {
                    let kinds = (u128::from(h.entity_kinds) << shift) | u128::from(h.host_kinds);
                    match u64::try_from(kinds) {
                        Ok(n) => Value::Uint(n),
                        Err(_) => Value::Uint128(kinds),
                    }
                }),
                ("spaces", Value::List(vec![])),
            ])
        })
        .collect();
    // What each handler system hears (declarations v15), when this engine's
    // declarations have the field: an engine before it scopes by ownership alone.
    let scopes: Option<Value> = bundle
        .schemas
        .fields("ScriptDecls")
        .ok()
        .filter(|fields| fields.iter().any(|f| f.name == "handler_scopes"))
        .map(|_| {
            Value::list(input.handlers.iter().filter_map(|h| {
                let scope = h.scope.as_ref()?;
                Some(Value::record([
                    ("system", Value::str(h.system.clone())),
                    (
                        "script_events",
                        Value::list(scope.script_events.iter().map(|k| Value::str(k.clone()))),
                    ),
                    (
                        "entity",
                        Value::list(scope.entity.iter().map(|(component, kinds)| {
                            Value::record([
                                ("component", Value::str(component.clone())),
                                ("kinds", Value::Uint(*kinds)),
                            ])
                        })),
                    ),
                ]))
            }))
        });
    // Its item scopes (declarations v16, added in place; items-1): an engine with
    // the field is always told, a mod with no item too.
    let has_item_scopes = bundle
        .schemas
        .fields("ScriptDecls")
        .is_ok_and(|fields| fields.iter().any(|f| f.name == "item_scopes"));
    let item_scopes: Option<Value> = has_item_scopes.then(|| {
        Value::list(input.handlers.iter().flat_map(|h| {
            h.scope.iter().flat_map(move |scope| {
                scope.items.iter().map(move |(component, kinds)| {
                    Value::record([
                        ("system", Value::str(h.system.clone())),
                        ("component", Value::str(component.clone())),
                        ("kinds", Value::Uint(*kinds)),
                    ])
                })
            })
        }))
    });
    if !has_item_scopes
        && input
            .handlers
            .iter()
            .any(|h| h.scope.as_ref().is_some_and(|s| !s.items.is_empty()))
    {
        return Err("this engine runs no item's code (no `ScriptDecls.item_scopes`)".into());
    }
    // Its component catch-ups (declarations v18, added in place; catchup-countdown
    // E-C1): an engine with the field is always told, a mod with none too.
    let has_catch_ups = bundle
        .schemas
        .fields("ScriptDecls")
        .is_ok_and(|fields| fields.iter().any(|f| f.name == "component_catch_ups"));
    if !has_catch_ups && !input.component_catch_ups.is_empty() {
        return Err(
            "this engine has no component catch-ups (no `ScriptDecls.component_catch_ups`)".into(),
        );
    }
    let component_catch_ups: Option<Value> = has_catch_ups.then(|| {
        Value::list(
            input
                .component_catch_ups
                .iter()
                .map(|k| Value::str(k.clone())),
        )
    });
    // The mod's timers and the system that runs them (declarations v15, added in
    // place): an engine with the fields is always told, a mod with no timer too.
    let has_timers = bundle
        .schemas
        .fields("ScriptDecls")
        .is_ok_and(|fields| fields.iter().any(|f| f.name == "entity_timers"));
    if !has_timers && !input.timers.is_empty() {
        return Err("this engine has no entity timers, which `on every` runs on".into());
    }
    let timers: Option<(Value, Value)> = has_timers.then(|| {
        (
            Value::list(input.timers.iter().map(|t| {
                Value::record([
                    ("id", Value::Uint(u64::from(t.id))),
                    ("component", Value::str(t.component.clone())),
                    ("name", Value::str(t.name.clone())),
                    ("line", Value::Uint(u64::from(t.line))),
                ])
            })),
            Value::str(input.timer_system.unwrap_or_default()),
        )
    });
    let manifest = |systems: Vec<Value>| {
        Value::record([
            ("plugin_id", Value::str(input.mod_id)),
            ("systems", Value::List(systems)),
            ("components", Value::List(components.clone())),
            ("host_resources", Value::List(vec![])),
        ])
    };
    // The payload shapes it was built against (v16, D07): an engine before them has
    // no such field, and the mod is not checked there.
    let has_payloads = bundle
        .schemas
        .fields("ModDeclarations")
        .is_ok_and(|fields| fields.iter().any(|f| f.name == "payloads"));
    // The parts whose version is a draft (v16, the engine's E1): an engine before
    // them has no such field, and takes every version as released.
    let has_drafts = bundle
        .schemas
        .fields("ModDeclarations")
        .is_ok_and(|fields| fields.iter().any(|f| f.name == "drafts"));
    // A brain hook's component and a task hook's waits (engine final list D13,
    // D15): an engine before them has no such fields.
    let hook_has = |name: &str| {
        bundle
            .schemas
            .fields("BrainHookDecl")
            .is_ok_and(|fields| fields.iter().any(|f| f.name == name))
    };
    let (hook_component, hook_sites) = (hook_has("component"), hook_has("sites"));
    // A function's callers (declarations v18): an engine before them has no such
    // field, and every function it is told of is open.
    let has_callers = bundle
        .schemas
        .fields("FunctionDecl")
        .is_ok_and(|fields| fields.iter().any(|f| f.name == "callers"));
    let mut value = Value::record([
        ("format_version", Value::Uint(u64::from(version))),
        (
            "start_context_version",
            Value::Uint(u64::from(start_version)),
        ),
        ("shared", Value::list([manifest(vec![])])),
        ("server", Value::list([manifest(systems)])),
        ("client", Value::list([manifest(client_systems)])),
        (
            "permissions",
            Value::record([
                (
                    "uses",
                    Value::list(input.uses.iter().map(|u| Value::str(u.clone()))),
                ),
                (
                    "declare",
                    Value::list(input.declared.nodes.iter().map(|(name, admin)| {
                        Value::record([
                            ("name", Value::str(name.clone())),
                            (
                                "default",
                                Value::unit(if *admin { "Admin" } else { "Player" }),
                            ),
                        ])
                    })),
                ),
                (
                    "limits",
                    Value::list(input.declared.limits.iter().map(|l| {
                        Value::record([
                            ("name", Value::str(l.name.clone())),
                            ("default_player", Value::Int(l.player)),
                            ("default_admin", Value::Int(l.admin)),
                            ("max", Value::Int(l.max)),
                        ])
                    })),
                ),
            ]),
        ),
        (
            "runtime",
            Value::some(Value::record([
                ("memory", Value::unit("Scratch")),
                ("tasks", Value::list(input.task_system.map(Value::str))),
            ])),
        ),
        (
            "tasks",
            if input.wait_sites.is_empty() {
                Value::Option(None)
            } else {
                Value::some(Value::record([(
                    "sites",
                    Value::list(input.wait_sites.iter().map(wait_site)),
                )]))
            },
        ),
        (
            "script",
            Value::some(Value::record(script_fields(
                vec![
                    ("handlers", Value::List(handlers)),
                    (
                        "block_timers",
                        Value::list(input.block_timers.iter().map(|t| {
                            Value::record([
                                ("name", Value::str(t.name.clone())),
                                ("block_type", Value::str(t.block_type.clone())),
                                ("form", timer_form(t.form, &t.settings)),
                                ("values", Value::List(Vec::new())),
                            ])
                        })),
                    ),
                    (
                        "kind_settings",
                        Value::list(
                            input
                                .block_kinds
                                .iter()
                                .map(|(key, ci)| (key.clone(), *ci, "manifold:block"))
                                .chain(
                                    // An item's settings are its kind's [O6; items-1].
                                    input
                                        .components
                                        .iter()
                                        .enumerate()
                                        .filter(|(_, c)| c.is_item() && !c.settings.is_empty())
                                        .map(|(ci, c)| {
                                            (
                                                format!(
                                                    "{}:{}",
                                                    input.prelude.key_ns(input.mod_id),
                                                    snake(&c.name)
                                                ),
                                                ci,
                                                "manifold:item-kind",
                                            )
                                        }),
                                )
                                .map(|(key, ci, registry)| {
                                    let c = &input.components[ci];
                                    Value::record([
                                        ("registry", Value::str(registry)),
                                        ("kind", Value::str(key.clone())),
                                        (
                                            "settings",
                                            Value::list(c.settings.iter().enumerate().map(
                                                |(i, s)| {
                                                    Value::record([
                                                        ("name", Value::str(s.name.clone())),
                                                        ("meta", setting_meta(c, i, input)),
                                                        (
                                                            "value",
                                                            Value::str(crate::blocks::ron_text(
                                                                &s.init,
                                                            )),
                                                        ),
                                                    ])
                                                },
                                            )),
                                        ),
                                    ])
                                }),
                        ),
                    ),
                    (
                        "block_catch_ups",
                        Value::list(input.block_catch_ups.iter().map(|k| Value::str(k.clone()))),
                    ),
                    (
                        "block_events",
                        Value::list(input.block_events.iter().map(|(k, kinds)| {
                            Value::record([
                                ("block_type", Value::str(k.clone())),
                                ("kinds", Value::Uint(u64::from(*kinds))),
                            ])
                        })),
                    ),
                    ("parts", Value::List(part_decls)),
                    ("field_roles", Value::List(roles)),
                    (
                        "synced_events",
                        Value::list(input.synced_events.iter().map(|(key, audience)| {
                            Value::record([
                                ("key", Value::str(key.clone())),
                                ("audience", Value::Uint(u64::from(*audience))),
                            ])
                        })),
                    ),
                    (
                        "requests",
                        Value::list(input.requests.iter().map(|r| {
                            Value::record([
                                ("component", Value::str(r.component.clone())),
                                ("name", Value::str(r.name.clone())),
                                ("max_bytes", Value::Uint(u64::from(r.max_bytes))),
                                ("per_second", Value::Uint(0)),
                            ])
                        })),
                    ),
                    (
                        "upgrades",
                        Value::list(input.upgrades.iter().map(|(part, f, variants)| {
                            let mut fields = vec![
                                ("component", Value::str(part.clone())),
                                ("function", Value::Uint(*f)),
                            ];
                            // `wire: Variants`; left out, the default `Scalars`, so
                            // an upgrade that reads no enum is declared as before.
                            if *variants {
                                fields.push(("wire", Value::unit("Variants")));
                            }
                            Value::record(fields)
                        })),
                    ),
                    (
                        "function_domains",
                        Value::list(
                            input
                                .functions
                                .iter()
                                .filter(|f| f.domains != FnDomains::None)
                                .map(|f| {
                                    let write = f.domains == FnDomains::System;
                                    Value::record([
                                        ("function", Value::Uint(f.id)),
                                        ("domains", domains_to(input.brains, write)),
                                    ])
                                }),
                        ),
                    ),
                    (
                        "brain_hooks",
                        Value::list(input.brain_hooks.iter().map(|h| {
                            use patina_sema::brains::SlotShape as S;
                            let shape = match h.shape {
                                S::Score => "Score",
                                S::Condition => "Condition",
                                S::Target => "Target",
                                S::Task => "Task",
                                S::Event => "Event",
                            };
                            let opt = |x: Option<u64>| match x {
                                Some(f) => Value::some(Value::Uint(f)),
                                None => Value::none(),
                            };
                            let mut fields = vec![
                                ("name", Value::str(h.name.clone())),
                                ("shape", Value::unit(shape)),
                                ("function", Value::Uint(h.function)),
                                ("resume", opt(h.resume)),
                                ("stop", opt(h.stop)),
                            ];
                            if hook_component {
                                fields.push(("component", Value::Uint(h.component)));
                            }
                            if hook_sites {
                                fields.push(("sites", Value::list(h.sites.iter().map(wait_site))));
                            }
                            Value::record(fields)
                        })),
                    ),
                    (
                        "motion_kinds",
                        Value::list(input.motion_kinds.iter().map(|(name, f)| {
                            Value::record([
                                ("name", Value::str(name.clone())),
                                ("function", Value::Uint(*f)),
                            ])
                        })),
                    ),
                    (
                        "predicted_handlers",
                        Value::list(input.predicted.iter().map(|p| {
                            Value::record([
                                ("function", Value::Uint(p.function)),
                                (
                                    "target",
                                    Value::variant(
                                        if p.item { "Item" } else { "Component" },
                                        Value::str(p.target.clone()),
                                    ),
                                ),
                                (
                                    "trigger",
                                    if p.motion_ended {
                                        Value::unit("MotionEnded")
                                    } else {
                                        Value::variant(
                                            if p.release { "Release" } else { "Press" },
                                            Value::str(p.action.clone()),
                                        )
                                    },
                                ),
                                (
                                    "writes",
                                    Value::list(p.writes.iter().map(|w| Value::str(w.clone()))),
                                ),
                                ("name", Value::str(p.name.clone())),
                            ])
                        })),
                    ),
                ],
                scopes,
                timers,
                item_scopes,
                component_catch_ups,
            ))),
        ),
        (
            "traits",
            Value::list(input.traits.iter().map(|t| {
                Value::record([
                    ("key", Value::str(t.key.clone())),
                    ("shape", Value::Uint(t.shape)),
                    (
                        "role",
                        match t.role {
                            TraitRole::Declares => Value::unit("Declares"),
                            TraitRole::Offers(component) => Value::variant(
                                "Offers",
                                Value::record([("component", Value::Uint(component))]),
                            ),
                            TraitRole::Uses => Value::unit("Uses"),
                        },
                    ),
                ])
            })),
        ),
        (
            "calls",
            if input.functions.is_empty()
                && input.method_calls.is_empty()
                && input.function_calls.is_empty()
            {
                Value::Option(None)
            } else {
                let methods = || {
                    Value::list(
                        input
                            .function_calls
                            .iter()
                            .map(|(id, ..)| Value::variant("Function", Value::Uint(*id)))
                            .chain(
                                input
                                    .method_calls
                                    .iter()
                                    .map(|id| Value::variant("Method", Value::Uint(*id))),
                            ),
                    )
                };
                Value::some(Value::record([
                    (
                        "functions",
                        Value::list(input.functions.iter().map(|f| {
                            let ids = |v: &[u64]| Value::list(v.iter().map(|x| Value::Uint(*x)));
                            let mut fields = vec![
                                ("id", Value::Uint(f.id)),
                                ("name", Value::str(f.name.clone())),
                                ("signature", Value::Uint(f.signature)),
                                (
                                    "access",
                                    Value::record([
                                        ("read_components", ids(&f.reads)),
                                        ("write_components", ids(&f.writes)),
                                    ]),
                                ),
                                // A function that runs the mod's own code may call
                                // what that code calls.
                                (
                                    "calls",
                                    if f.domains != FnDomains::None {
                                        methods()
                                    } else {
                                        Value::List(vec![])
                                    },
                                ),
                                ("predicted", Value::Bool(f.predicted)),
                            ];
                            // A function's callers (declarations v18): an engine
                            // before them has no such field.
                            if has_callers {
                                fields.push((
                                    "callers",
                                    match &f.callers {
                                        None => Value::none(),
                                        Some(names) => Value::some(Value::list(
                                            names.iter().map(|n| Value::str(n.clone())),
                                        )),
                                    },
                                ));
                            }
                            Value::record(fields)
                        })),
                    ),
                    (
                        "systems",
                        Value::list(
                            input
                                .systems
                                .iter()
                                .filter(|_| {
                                    !input.method_calls.is_empty()
                                        || !input.function_calls.is_empty()
                                })
                                .map(|s| {
                                    Value::record([
                                        ("system", Value::str(s.name.clone())),
                                        ("calls", methods()),
                                    ])
                                }),
                        ),
                    ),
                    (
                        "offers",
                        Value::list(input.offers.iter().map(|o| {
                            Value::record([
                                ("component", Value::Uint(o.component)),
                                ("method", Value::Uint(o.method)),
                                ("function", Value::Uint(o.function)),
                            ])
                        })),
                    ),
                    // What it was built against: the host refuses it at load when
                    // one is gone or its signature changed.
                    (
                        "uses",
                        Value::list(input.function_calls.iter().map(|(id, name, sig)| {
                            Value::record([
                                ("function", Value::Uint(*id)),
                                ("name", Value::str(name.clone())),
                                ("signature", Value::Uint(*sig)),
                            ])
                        })),
                    ),
                ]))
            },
        ),
    ]);
    if has_payloads && let Value::Struct(fields) = &mut value {
        fields.push((
            "payloads".to_string(),
            Value::list(input.payloads.iter().map(|(schema, hash)| {
                Value::record([
                    ("schema", Value::str(schema.clone())),
                    ("hash", Value::str(hash.clone())),
                ])
            })),
        ));
    }
    if has_drafts && let Value::Struct(fields) = &mut value {
        fields.push((
            "drafts".to_string(),
            Value::list(input.drafts.iter().map(|d| Value::str(d.clone()))),
        ));
    }
    patina_host::value::encode(&bundle.schemas, &def.shape, &value)
}

/// Whether a value of type `ty` names an entity anywhere in it: an entity, a thing
/// found through a trait, or a list, map, record or optional holding one.
pub fn names_an_entity(ty: Ty) -> bool {
    match ty {
        Ty::Thing(_) => true,
        t if t.is_carrier() => true,
        Ty::Opt(t) | Ty::List(t) => names_an_entity(*t),
        Ty::Map(kv) => names_an_entity(kv.0) || names_an_entity(kv.1),
        Ty::Struct(s) => s.fields.iter().any(|(_, t)| names_an_entity(*t)),
        _ => false,
    }
}

/// A record's field kind: its fields in order, each named.
/// The paths in a value of type `ty` at `path` that hold a player or a moment,
/// and the role each takes: record fields by name, a map entry's `value`, a list's
/// or an optional's element implicitly.
fn role_paths(ty: Ty, path: String, out: &mut Vec<(String, &'static str)>) {
    match ty {
        t if t.is_narrowed() => out.push((path, "Player")),
        Ty::Moment => out.push((path, "Moment")),
        // Text: the engine's message [C11; screens-text-1].
        Ty::Text => out.push((path, "Text")),
        Ty::Opt(t) => role_paths(*t, path, out),
        Ty::Struct(s) => {
            for (n, t) in &s.fields {
                role_paths(*t, format!("{path}.{n}"), out);
            }
        }
        // A map's key and value by their record's names: a player key is a
        // player's too [lang-core-2].
        Ty::Map(kv) => {
            if kv.0.is_narrowed() || kv.0 == Ty::Moment {
                role_paths(kv.0, format!("{path}.key"), out);
            }
            role_paths(kv.1, format!("{path}.value"), out)
        }
        // A list's items are at the list's own path: the engine walks into each
        // [lang-core-2].
        Ty::List(t) => role_paths(*t, path, out),
        _ => {}
    }
}

fn record_kind(
    fields: Vec<(String, Ty)>,
    prelude: &HostPrelude,
    registries: &BTreeMap<String, String>,
) -> Value {
    Value::variant(
        "Record",
        Value::list(fields.into_iter().map(|(n, t)| {
            Value::record([
                ("name", Value::str(n)),
                ("kind", field_kind(t, prelude, registries)),
            ])
        })),
    )
}
