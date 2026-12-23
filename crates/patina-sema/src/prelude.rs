//! The host prelude: a host's surface written in Patina (docs/compiler-architecture.md,
//! "Bindings: Patina names to host functions"). A host ships a `.pta` file of `host`
//! items and enums; each `host fn`, `host let` and `host event` gives a Patina
//! signature and names the host target it is, by the host description's own names
//! (`"Player.tell"`). The checker reads only this; the host backend lowers each target.
//!
//! A target is one of: a member or event of the host description (`"Player.tell"`,
//! `"Entity.interacted"`), something the backend makes in the guest (`"guest:…"`), or
//! nothing: a signature this host has no implementation for yet, which checks but
//! fails the run that calls it.

use patina_host::BindingId;
use patina_syntax::ast::{self, HostKind};
use patina_syntax::{TextRange, parse_file};

use crate::diag::Diagnostic;
use crate::surface::{KindClass, ModifierClass, Words};
use crate::ty::{HostTy, Repr, Ty};

/// A `host type`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostTypeSig {
    pub name: String,
    pub repr: Repr,
    /// For an asset type, the host's asset kind (`item`, `sound`).
    pub asset_kind: Option<String>,
}

/// What follows an enum's name in the type an `upgrade(old)` reads an older release's
/// value of it as, when that release's cases weren't today's (`Weather as saved`).
pub const AS_SAVED: &str = " as saved";

/// An enum of the prelude.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumSig {
    pub name: String,
    pub cases: Vec<String>,
    /// `pub enum`: the mod's dependents see it [X4].
    pub public: bool,
}

/// What predicted code may do with a host binding (P3; the host description's
/// `rollback` column): the backend fills it in from its host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RollbackUse {
    /// Answered by the press's reaction on the presser's own body (motion, cues,
    /// cooldowns, traces): predicted and undone with it.
    Route,
    /// A read of what the player's machine has.
    Read,
    /// Only the server may: in predicted code it goes in `server { }`.
    #[default]
    Authority,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberKind {
    /// `host fn`: called with arguments.
    Fn,
    /// `host let`: read as a field.
    Let,
    /// `host set`: set as a field (`brain.keep_awake = true`), never read: its one
    /// parameter is the value [H7; creatures-1].
    Set,
}

/// A parameter: the first is bare, the rest labelled with their names [C12].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamSig {
    pub name: String,
    pub ty: Ty,
    /// What a labelled parameter takes when the call leaves it out.
    pub default: Option<crate::items::Const>,
    /// `look` before a unique type: the function only reads the value, and the
    /// caller keeps it [A6]. Any other parameter of a unique type takes it.
    pub look: bool,
}

/// A `host fn` or `host let` on a receiver type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostMember {
    pub receiver: Ty,
    pub name: String,
    pub kind: MemberKind,
    pub params: Vec<ParamSig>,
    pub result: Ty,
    /// The host target; `None` when this host has none yet.
    pub target: Option<String>,
    pub id: BindingId,
    pub doc: String,
    /// What predicted code may do with it [P3].
    pub rollback: RollbackUse,
    /// What a `host fn` fails with: `fails BagFull` [A1].
    pub fails: Option<Ty>,
    /// Code that computes only (a brain's score, condition or target [H3]) may
    /// call it: the host admits it in `read` mode. Said by the backend, from the
    /// host description's call modes; false until then, so a member no host
    /// describes counts as a change.
    pub reads: bool,
    /// Its target is named, but this host's backend doesn't build it yet: it is
    /// unavailable, as a member with no target is (a warning where it is used, a
    /// failed run when it is called). Said by the backend.
    pub pending: bool,
    /// Client code may call it: the host answers it on a player's machine (its
    /// description's `sides` is `client` or `both`), or the guest makes it there.
    /// Said by the backend; false until then, so a member no host describes is the
    /// server's [P6; rung 14].
    pub local_side: bool,
    /// The permission nodes a mod lists in its `[permissions] uses` for this call:
    /// `needs "item.give"` in the prelude, one clause each [FL C09].
    pub needs: Vec<HostNeeds>,
}

/// What a host function needs of the mod that calls it [FL C09].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostNeeds {
    /// The permission node: `item.give`.
    pub node: String,
    /// The parameter whose argument, when given, is what needs the node (`when
    /// owner` of `World.spawn`): a call that leaves it out needs nothing.
    pub when: Option<usize>,
}

/// A `host event`: what a unit's `on` handler hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostEventSig {
    pub name: String,
    /// Parameters by position [D21]. An `Entity` parameter may be filtered to
    /// `Player`.
    pub params: Vec<ParamSig>,
    pub target: Option<String>,
    pub id: BindingId,
    pub doc: String,
}

/// A host's surface, read from its prelude.
/// A struct: the prelude's or the mod's [A4].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructSig {
    pub name: String,
    /// Its type (a [`Ty::Struct`]): the fields and their types.
    pub ty: Ty,
    /// Each field's default, when it has one [Q2].
    pub defaults: Vec<Option<crate::items::Const>>,
    /// Each field whose default is written but is a mistake (reported at the
    /// struct): a literal that leaves the field out says nothing more.
    pub broken: Vec<bool>,
    /// Where each field's type is written.
    pub field_ranges: Vec<TextRange>,
    /// The traits it offers, by index in [`HostPrelude::traits`] [X3].
    pub traits: Vec<u16>,
    pub public: bool,
    /// The file it is declared in (empty for the prelude's) and its name's range.
    pub file: String,
    pub name_range: TextRange,
    /// For each field that is a `ref` (or a list of them), the record type it names:
    /// in a run the field is the record's id, a `string` [Q6].
    pub refs: Vec<Option<String>>,
    /// Each field that is the host's data script type (or a list of them,
    /// [`HostPrelude::script`]): a unit's function that computes only, which data
    /// names `Script("world.Homes.has_bed")`;
    /// in a run the field is the name, a `string` [Q1].
    pub scripts: Vec<bool>,
    /// Each field marked `any` (`any requires_any: [ref Quest]`): a list of `ref`s of
    /// which one is enough, so the circle check takes it as a way out [Q39].
    pub any_of: Vec<bool>,
}

impl StructSig {
    /// Whether it holds what only data can give it in this compiler: a trait's
    /// struct or a `ref`. A list is written out anywhere, a struct's field included
    /// [decisions: Lists].
    pub fn from_data_only(&self) -> bool {
        self.refs.iter().any(Option::is_some)
            || self.shape().fields.iter().any(|(_, t)| {
                let t = match t {
                    Ty::Opt(inner) => **inner,
                    t => *t,
                };
                matches!(t, Ty::Trait(_))
            })
    }

    pub fn shape(&self) -> &crate::ty::StructTy {
        match &self.ty {
            Ty::Struct(s) => s,
            _ => unreachable!("a struct's type is a struct"),
        }
    }
}

/// One function a trait promises [X3].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraitFn {
    pub name: String,
    pub params: Vec<(String, Ty)>,
    /// Each parameter's default, for a call through the trait that leaves it out.
    pub defaults: Vec<Option<crate::items::Const>>,
    pub ret: Ty,
    /// What it fails with, when the trait says it may [X3].
    pub fails: Option<Ty>,
    /// It has a default (`=> false`): an offerer may leave it out.
    pub has_default: bool,
    /// `acts`: it may change the world; an offerer's function says so too [Q5].
    pub acts: bool,
    /// What its `///` lines say: why it computes only, for the error that says so.
    pub doc: Option<String>,
}

/// An event a trait promises: its name and the values it carries, each named,
/// which every offerer raises with and every hearer is given after the thing that
/// raised it [X3; trait events, 2026-12-04].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TraitEvent {
    pub name: String,
    pub params: Vec<(String, Ty)>,
}

/// A trait: what the types offering it promise [X3].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraitSig {
    pub name: String,
    pub fns: Vec<TraitFn>,
    pub events: Vec<TraitEvent>,
    pub public: bool,
    pub file: String,
    pub name_range: TextRange,
    /// What holds it holds, as its declaration says: every mod reads a trait alike,
    /// from its own declaration or its interface's [stage 41].
    pub kind: TraitKind,
}

/// What a trait's slot (a parameter, a field, a result) holds, as the trait's
/// declaration says: `value trait Shape` or `trait Glows` [X3; stage 41].
///
/// Units offer either kind; structs offer only a value trait (P0436). A thing that
/// offers a value trait is still found (`world.all(T)`), raises its events and is
/// called through it, as a thing ([`Ty::Thing`]); a slot written with the trait's
/// name holds a struct's value ([`Ty::Trait`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TraitKind {
    /// A thing found in the world that offers it: a unit, a block.
    #[default]
    Thing,
    /// Any struct's value that offers it, a dependent's too.
    Value,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostPrelude {
    /// The host's words: its kinds of declaration, modifiers, contexts and
    /// triggers, and the words its prelude writes for type representations
    /// ([`crate::surface`]). Empty for a host with none.
    pub surface: patina_host::SurfaceProfile,
    /// What the host's backend can't carry of the language, which the checker
    /// refuses where it is written ([`crate::limits`]). Empty for a backend that
    /// carries all of it; the backend fills it in the prelude it gives.
    pub limits: crate::limits::Limits,
    pub types: Vec<HostTypeSig>,
    pub enums: Vec<EnumSig>,
    /// Enums whose cases carry values (each a [`Ty::Payload`]) [A3].
    pub payloads: Vec<Ty>,
    /// Structs, the prelude's then the mod's [A4].
    pub structs: Vec<StructSig>,
    /// Traits, the prelude's then the mod's [X3].
    pub traits: Vec<TraitSig>,
    pub members: Vec<HostMember>,
    pub events: Vec<HostEventSig>,
    /// Values named on their own: `world`, `Side` (their receiver is `Unit`).
    pub globals: Vec<HostMember>,
    /// The asset kinds only the server can resolve (a loot table, a team kind):
    /// predicted code reads a setting of such a kind inside `server { }` only.
    /// The host says which (its `rollback_assets`); empty when it says nothing.
    pub authority_assets: std::collections::BTreeSet<String>,
    /// The mod being built, by its id (`frostcraft`); empty for a host's prelude
    /// alone. Messages name it, and a trait's functions are numbered under it.
    pub module: String,
    /// The screens the mod knows (its own and its dependencies'), each key with what
    /// it is about (`world`, `me`, …): where a screen's close is heard
    /// [C5; items-screens-1].
    pub views: Vec<(String, String)>,
    /// The mod's conserved amount types and its dependencies', by name, in the
    /// order a `Ty::Conserved` numbers them: a struct's field may be one
    /// [A6; lang-core-4]. Empty for a host's prelude alone.
    pub conserved_names: Vec<String>,
    /// Each of the mod's enum cases written with `was`: the enum, the case and its
    /// old names, newest first. A saved value of an old case loads as the case
    /// [O5; versioning-1].
    pub case_were: Vec<(String, String, Vec<String>)>,
    /// Each of the mod's structs written with `was`: its old names, newest first. A
    /// trait value saved under one reads back as the struct [Q7; versioning-1].
    pub struct_were: Vec<(String, Vec<String>)>,
    /// The mods it lists as dependencies, by id [X1]. A mod not among them is
    /// unknown here.
    pub deps: Vec<String>,
    /// Those of `deps` that ship no interface (built by a toolchain that writes
    /// none), each with the host's help on why and how to rebuild it
    /// ([`crate::Interface::missing`]): a use of one's names is P0233.
    pub no_interface: std::collections::BTreeMap<String, String>,
    /// Those of `deps` whose interface another toolchain wrote: a mistake in one is
    /// told as a mistake in the mod's own files is, since no Patina build refused it.
    pub other_toolchain: std::collections::BTreeSet<String>,
    /// Those of `deps` its `mod.toml` marks `optional = true`: their names exist only
    /// inside `if mod` [X5; crossmod-1 O].
    pub optional: std::collections::BTreeSet<String>,
    /// Where each type of a dependency comes from: the type's name, and its mod
    /// [X1]. A type of the host's or of the mod being built has no entry.
    pub origins: std::collections::BTreeMap<String, String>,
    /// The mod's own types that are `pub`: its dependents see them [X4].
    pub publics: std::collections::BTreeSet<String>,
    /// What a dependency's surface marks `deprecated("…")`, with its words: a type
    /// or unit by its name, a unit's member as `Component.member`. A use
    /// of one is a warning, P0449 [X6; crossmod-1 I].
    pub deprecated: std::collections::BTreeMap<String, String>,
    /// A name two dependencies both declare, with the two mods: neither is in
    /// scope, and using the name is an error where it is used [X1].
    pub clashes: Vec<(String, String, String)>,
    /// The mod's type table for its dependencies' types whose bare name is not
    /// theirs in the mod's code, because another dependency or the mod itself has a
    /// type of the name: the dependency and the type's name, and the name the type is
    /// held under (`beltworks.Speed`). Code names one qualified (`beltworks.Speed`)
    /// or through an `import`; the dependency's own surface names it bare [X1; the
    /// owner's decision, 2026-12-04].
    pub held_types: std::collections::BTreeMap<(String, String), String>,
    /// Each dependency's surface file, by its path, and the dependency: a type it
    /// names bare is its own first ([`Self::type_name_in`]) [X1].
    pub type_files: std::collections::BTreeMap<String, String>,
    /// The names of the host's types and enums that the mod's own types took: in
    /// the mod's code the name is the mod's, and the host's values keep their type
    /// (`entity.aim` is still the engine's `Aim`). A name the prelude gains later
    /// never breaks a mod that already had it.
    pub shadowed: std::collections::BTreeSet<String>,
    /// How many of [`Self::enums`] are the host's own: the mod's and its
    /// dependencies' come after them. None until a mod's types are declared.
    pub host_enums: Option<usize>,
    /// How many of [`Self::payloads`] are the host's own, as [`Self::host_enums`]
    /// says of the plain enums: a mod's enum whose cases carry values may take the
    /// name of one of the host's (`enum Step`) [X1; the owner's decision,
    /// 2026-11-14].
    pub host_payloads: Option<usize>,
    /// How many of [`Self::structs`] and [`Self::traits`] are the host's own, as
    /// [`Self::host_enums`] says of the enums: a mod's struct or trait may take the
    /// name of one of the host's (`struct Body`, `trait Motion`), and the host's is
    /// `engine.Body` in its code [X1; the owner's decisions, 2026-11-14 and
    /// 2026-12-04].
    pub host_structs: Option<usize>,
    pub host_traits: Option<usize>,
    /// The defaults of the values a case carries, where any has one: the enum (a
    /// [`Ty::Payload`]), the case, and each value's default in order (`enum
    /// Outcome { done, failed(reason: Fail = .other) }`, so `.failed` is
    /// `.failed(.other)`) [H4].
    pub case_defaults: Vec<(Ty, u16, Vec<Option<crate::items::Const>>)>,
    /// Each enum case's value a raise sums (`picked_up(kind: Item, sum amount:
    /// int)`): the enum, the case and the value's place among the case's [rung 13,
    /// E4].
    pub case_sums: Vec<(Ty, u16, u16)>,
    /// The kinds of data file the mod declares [Q2].
    pub data_kinds: Vec<DataKindSig>,
    /// The `pub` kinds of data file its dependencies declare, as their surfaces say
    /// (`pub data Chapter in "quests/"`): the mod writes files of them in its own
    /// `data/` folder, keyed in its own namespace, and the build checks them
    /// against the dependency's structs [Q2; K5].
    pub dep_data_kinds: Vec<DataKindSig>,
    /// The host translates text on each reader's machine [C11; screens-text-1]: a
    /// text value is its message, a key and arguments, so a float, a time and a
    /// moment in text are written for the reader, and text never goes into a
    /// `string`. `false`: text is its words, as a string is.
    pub text_per_reader: bool,
    /// Each unit the mod's code can name (its own and its dependencies'), by
    /// name, and its key (`game:party`): a team's kind is a unit, and its
    /// `manifold:team-kind` entry is keyed like it, so a unit named where a
    /// `TeamKind` is wanted is that key [M6; rung 13].
    pub unit_keys: std::collections::BTreeMap<String, String>,
    /// The namespace a mod keys what it declares in, by mod id, where it is not the
    /// mod's id: its `mod.toml`'s `namespace` (`base-items` keys `base:coins`). The
    /// mod being built's and each dependency's [K1].
    pub key_namespaces: std::collections::BTreeMap<String, String>,
    /// The mod's type aliases and its dependencies' `pub` ones, each spelled out
    /// (`pub type Critter = Entity with Stats, Brain`) [F12, F16].
    pub aliases: Vec<AliasSig>,
    /// Each file's `import`s [D6, X1].
    pub imports: Vec<Import>,
    /// Each dependency's `pub` unit: its mod, its name, and the name the mod
    /// being built holds it under. That is its own name, unless the mod or another
    /// dependency has a unit of that name: then `beltworks.Conveyor`, which code
    /// names by qualifying it or through an `import` [X1].
    pub dep_units: Vec<(String, String, String)>,
    /// Each dependency's `sync(viewers)` vars its surface marks, as `<unit
    /// key>.<var>` (`base:auction.bids`): what a screen client code opens may not
    /// show (P0891) [A5].
    pub dep_viewers: std::collections::BTreeSet<String>,
    /// Every `Script("…")` name the mod's data files write, in name order, once
    /// each: what a `Script` value can be when its code calls it
    /// (`condition(player)`) [Q1; the owner's decision, 2026-12-04].
    pub data_scripts: Vec<String>,
    /// The `Script("…")` names the mod's data files write in a dependency's struct,
    /// in name order, once each: that dependency's code calls them through the
    /// engine (`calls.call-script`), so the mod offers each [Q1; the owner's
    /// decision, 2026-12-05].
    pub scripts_offered: Vec<String>,
}

/// `pub type Critter = Entity with Stats, Brain`: a name for a type and the
/// units it carries [F12, F16]. Spelled out wherever it is named: `Critter
/// with Stone` is an `Entity` with `Stats`, `Brain` and `Stone`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AliasSig {
    pub name: String,
    /// The type it names, its `?` included.
    pub ty: Ty,
    /// That type's name, every alias spelled out: `Entity` for `StoneCritter`.
    pub base: String,
    /// The units it carries, an alias it names first: `Stats, Brain, Stone`.
    pub with: Vec<String>,
    /// The units its own `with` names, where it names them: what the build
    /// checks against the mod's units, at the alias.
    pub own_with: Vec<(String, TextRange)>,
    pub public: bool,
    pub file: String,
    pub name_range: TextRange,
    /// The dependency it is from, by its surface; none for the mod's own.
    pub origin: Option<String>,
    /// The type as written: `Entity with Stats, Brain`, for hover.
    pub written: String,
}

/// `import beltworks.Conveyor as Belt` in a file: what the file calls it, and the
/// mod and the name it has there [D6, X1].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Import {
    pub file: String,
    pub called: String,
    pub module: String,
    pub name: String,
}

impl HostPrelude {
    /// For a type that names an asset only the server can resolve, or a list of
    /// them, the asset's kind (`loot_table`).
    pub fn authority_asset(&self, ty: Ty) -> Option<&str> {
        let Ty::Host(h) = ty.item().unwrap_or(ty) else {
            return None;
        };
        if h.repr != Repr::Asset {
            return None;
        }
        let kind = self.types.get(h.id as usize)?.asset_kind.as_deref()?;
        self.authority_assets.contains(kind).then_some(kind)
    }

    pub fn event(&self, name: &str) -> Option<&HostEventSig> {
        self.events.iter().find(|e| e.name == name)
    }

    /// The defaults of the values case `case` of enum `ty` carries, one for each
    /// (none where a value has no default).
    /// The value case `case` of enum `ty` sums, if it has one [rung 13, E4].
    pub fn case_sum(&self, ty: Ty, case: usize) -> Option<usize> {
        self.case_sums
            .iter()
            .find(|(t, c, _)| *t == ty && usize::from(*c) == case)
            .map(|(_, _, f)| usize::from(*f))
    }

    /// Whether some case of enum `ty` sums a value: a raise of it may go summed.
    pub fn sums(&self, ty: Ty) -> bool {
        self.case_sums.iter().any(|(t, ..)| *t == ty)
    }

    pub fn case_defaults(&self, ty: Ty, case: usize) -> Vec<Option<crate::items::Const>> {
        self.case_defaults
            .iter()
            .find(|(t, c, _)| *t == ty && usize::from(*c) == case)
            .map(|(_, _, d)| d.clone())
            .unwrap_or_default()
    }

    /// The member `name` of `receiver`; the narrowed carrier (a `Player`) also has
    /// the carrier's (its body's, an `Entity`'s) members. A name both read and set
    /// (a `host let` and a `host set`) is the one read, wherever the prelude
    /// declares each: a place it is assigned to finds the one set itself.
    pub fn member(&self, receiver: Ty, name: &str) -> Option<&HostMember> {
        let own = |m: &&HostMember| m.receiver == receiver && m.name == name;
        self.members
            .iter()
            .filter(own)
            .find(|m| m.kind != MemberKind::Set)
            .or_else(|| self.members.iter().find(own))
            .or_else(|| {
                // A player is an entity (its body), and a placed thing or a team
                // is one by its lasting id [M1, M6]: what an entity has, they have.
                (receiver.is_narrowed()
                    || matches!(receiver, Ty::Host(h) if h.repr == crate::ty::Repr::Placed))
                .then(|| {
                    self.members
                        .iter()
                        .find(|m| m.receiver.is_carrier() && m.name == name)
                })
                .flatten()
            })
    }

    pub fn members_of(&self, receiver: Ty) -> impl Iterator<Item = &HostMember> {
        self.members.iter().filter(move |m| {
            m.receiver == receiver || (receiver.is_narrowed() && m.receiver.is_carrier())
        })
    }

    /// The host's carrier (its profile's `carrier` handle, Manifold's `Entity`):
    /// the type of a unit's holder. An error type for a host that declares none,
    /// which every check accepts.
    pub fn carrier(&self) -> Ty {
        self.role(|r| matches!(r, Repr::Carrier(_)))
    }

    /// The host's narrowed carrier (its profile's `narrowed` handle, Manifold's
    /// `Player`); an error type for a host that declares none.
    pub fn narrowed(&self) -> Ty {
        self.role(|r| matches!(r, Repr::Narrowed(_)))
    }

    /// The prelude's global that plays `role` (the profile's `globals`,
    /// [`patina_host::roles::GlobalRole`]; Manifold's `world` and `data`), if one does.
    pub fn global_for(&self, role: patina_host::roles::GlobalRole) -> Option<&HostMember> {
        self.global(self.surface.global_for(role)?)
    }

    /// The host's type that plays `role` (the profile's `types.roles`,
    /// [`patina_host::roles::TypeRole`]; Manifold's `Vec3`, `BlockPos`, …), if one
    /// does: the host's own, whatever a mod's type of the name hides.
    pub fn role_ty(&self, role: patina_host::roles::TypeRole) -> Option<Ty> {
        self.host_ty(self.surface.types.type_for(role)?)
    }

    /// The name of the host's type that plays `role`, if one does.
    pub fn role_name(&self, role: patina_host::roles::TypeRole) -> Option<&str> {
        self.surface.types.type_for(role)
    }

    /// The host's data script type, when it has one (its profile's `types.script`,
    /// [`patina_host::types::ScriptDecl`]; Manifold's `Script`): a struct's field of
    /// it names one of the mod's functions in data, which code calls with one value
    /// of [`HostPrelude::script_takes`] for a `bool`.
    pub fn script(&self) -> Option<&patina_host::types::ScriptDecl> {
        self.surface.types.script.as_ref()
    }

    /// Whether `name` is the host's data script type ([`HostPrelude::script`]).
    pub fn is_script_type(&self, name: &str) -> bool {
        self.script().is_some_and(|d| d.name == name)
    }

    /// The type of the one value a data script is called with (the profile's
    /// `takes`; Manifold's `Player`); an error type for a host with no data script
    /// type, or one whose `takes` names no type of its prelude.
    pub fn script_takes(&self) -> Ty {
        self.script()
            .and_then(|d| self.host_ty(&d.takes))
            .unwrap_or(Ty::Error)
    }

    /// The type of the host's clock literal (`20:00`; Manifold's `TimeOfDay`), if
    /// it has one.
    pub fn clock(&self) -> Option<Ty> {
        Some(self.role(|r| matches!(r, Repr::Clock(_)))).filter(|t| !t.is_error())
    }

    fn role(&self, is: impl Fn(Repr) -> bool) -> Ty {
        self.types
            .iter()
            .position(|t| is(t.repr))
            .map_or(Ty::Error, |i| {
                Ty::Host(HostTy {
                    id: i as u16,
                    repr: self.types[i].repr,
                })
            })
    }

    /// The index in [`Self::types`] of the host type `name` names, an alias of a
    /// handle (`Holder`) naming its handle.
    fn type_index(&self, name: &str) -> Option<usize> {
        let name = self
            .surface
            .types
            .aliases
            .get(name)
            .map_or(name, String::as_str);
        self.types.iter().position(|t| t.name == name)
    }

    /// Whether `name` is a type the host builds in (a handle, an alias of one, its
    /// clock's type): a word of the language to scripts, which no type of theirs
    /// may take.
    pub fn is_built_in(&self, name: &str) -> bool {
        self.surface.types.is_built_in(name)
    }

    pub fn binding(&self, id: BindingId) -> Option<&HostMember> {
        self.members
            .iter()
            .chain(&self.globals)
            .find(|m| m.id == id)
    }

    /// What the profile's lowering says of member `m` beyond a call, by its target
    /// ([`patina_host::lowering::MemberLowering`]): the roles the checker finds a member by
    /// (`steady`, `makes_carrier`, `label`, `part`).
    pub fn lowering_of(&self, m: &HostMember) -> Option<&patina_host::lowering::MemberLowering> {
        self.surface.lowering.member(m.target.as_deref()?)
    }

    /// The members whose call makes a carrier (`makes_carrier`), each with the
    /// name of the value it is called on (`world`, `spawn`): how a script writes
    /// the call.
    pub fn carrier_makers(&self) -> Vec<(&str, &str)> {
        self.members
            .iter()
            .filter(|m| self.lowering_of(m).is_some_and(|l| l.makes_carrier))
            .flat_map(|m| {
                self.globals
                    .iter()
                    .filter(move |g| g.result == m.receiver)
                    .map(move |g| (g.name.as_str(), m.name.as_str()))
            })
            .collect()
    }

    /// A value named on its own: `world`.
    pub fn global(&self, name: &str) -> Option<&HostMember> {
        self.globals.iter().find(|m| m.name == name)
    }

    /// Every binding: members, then globals.
    pub fn all_members(&self) -> impl Iterator<Item = &HostMember> {
        self.members.iter().chain(&self.globals)
    }

    /// Say what predicted code may do with binding `id` [P3].
    pub fn set_rollback(&mut self, id: BindingId, p: RollbackUse) {
        for m in self.members.iter_mut().chain(self.globals.iter_mut()) {
            if m.id == id {
                m.rollback = p;
            }
        }
    }

    /// Say whether code that computes only may call binding `id` [H3].
    pub fn set_reads(&mut self, id: BindingId, reads: bool) {
        for m in self.members.iter_mut().chain(self.globals.iter_mut()) {
            if m.id == id {
                m.reads = reads;
            }
        }
    }

    /// Say whether client code may call binding `id` [P6; rung 14].
    pub fn set_local_side(&mut self, id: BindingId, local_side: bool) {
        for m in self.members.iter_mut().chain(self.globals.iter_mut()) {
            if m.id == id {
                m.local_side = local_side;
            }
        }
    }

    /// Say that binding `id`'s target is not built by this host's backend yet.
    pub fn set_pending(&mut self, id: BindingId) {
        for m in self.members.iter_mut().chain(self.globals.iter_mut()) {
            if m.id == id {
                m.pending = true;
            }
        }
    }

    /// The host's own type, plain enum or enum whose cases carry values called
    /// `name`, whatever the mod calls its own: for the compiler's own lookups
    /// (`Vec3`, `AmountError`, `Outcome`) and for `engine.Step`.
    pub fn host_ty(&self, name: &str) -> Option<Ty> {
        if let Some(i) = self.type_index(name) {
            return Some(Ty::Host(HostTy {
                id: i as u16,
                repr: self.types[i].repr,
            }));
        }
        let own = self.host_enums.unwrap_or(self.enums.len());
        if let Some(i) = self.enums[..own].iter().position(|e| e.name == name) {
            return Some(Ty::Enum(i as u16));
        }
        let own = self.host_payloads.unwrap_or(self.payloads.len());
        if let Some(p) = self.payloads[..own]
            .iter()
            .find(|p| matches!(p, Ty::Payload(x) if x.name == name))
        {
            return Some(*p);
        }
        let own = self.host_structs.unwrap_or(self.structs.len());
        if let Some(s) = self.structs[..own].iter().find(|s| s.name == name) {
            return Some(s.ty);
        }
        self.host_trait(name).map(Ty::Trait)
    }

    /// The host's own trait called `name`, whatever the mod calls its own: the
    /// engine's `Motion` of `engine.Motion` and of the compiler's own lookups.
    pub fn host_trait(&self, name: &str) -> Option<u16> {
        let own = self.host_traits.unwrap_or(self.traits.len());
        self.traits[..own]
            .iter()
            .position(|t| t.name == name)
            .map(|i| i as u16)
    }

    /// The trait code names `name`: the mod's own (or a dependency's) before the
    /// host's of the name, which the mod's hides (`trait Motion`) [X1].
    pub fn trait_named(&self, name: &str) -> Option<u16> {
        self.traits
            .iter()
            .rposition(|t| t.name == name)
            .map(|i| i as u16)
    }

    /// Whether trait `id` is the host's own.
    pub fn is_host_trait(&self, id: u16) -> bool {
        (id as usize) < self.host_traits.unwrap_or(self.traits.len())
    }

    /// Whether `ty` is the host's enum whose cases carry values, hidden by the
    /// mod's own of its name (`enum Step`): a message names it "the engine's
    /// `Step`".
    pub fn hidden_payload(&self, ty: Ty) -> bool {
        match ty {
            Ty::Payload(p) => {
                let own = self.host_payloads.unwrap_or(self.payloads.len());
                self.shadowed.contains(&p.name) && self.payloads[..own].contains(&ty)
            }
            // The host's struct, when the mod has one of its name (`struct Body`).
            Ty::Struct(s) => s.host && self.shadowed.contains(&s.name),
            _ => false,
        }
    }

    /// A type named in source: a built-in or one of the prelude's.
    pub fn ty(&self, name: &str) -> Option<Ty> {
        if let Some(t) = Ty::builtin(name) {
            return Some(t);
        }
        if self.shadowed.contains(name) {
            // The mod's own, declared after the host's.
            let own = self.host_enums.unwrap_or(self.enums.len());
            if let Some(i) = self.enums[own..].iter().position(|e| e.name == name) {
                return Some(Ty::Enum((own + i) as u16));
            }
            let own = self.host_payloads.unwrap_or(self.payloads.len());
            if let Some(p) = self.payloads[own..]
                .iter()
                .find(|p| matches!(p, Ty::Payload(x) if x.name == name))
            {
                return Some(*p);
            }
            // The mod's struct or trait, after the host's of the name.
            if let Some(s) = self.structs.iter().rev().find(|s| s.name == name) {
                return Some(s.ty);
            }
            return self.trait_named(name).map(Ty::Trait);
        }
        if let Some(i) = self.type_index(name) {
            return Some(Ty::Host(HostTy {
                id: i as u16,
                repr: self.types[i].repr,
            }));
        }
        if let Some(e) = self
            .enums
            .iter()
            .position(|e| e.name == name)
            .map(|i| Ty::Enum(i as u16))
        {
            return Some(e);
        }
        if let Some(p) = self
            .payloads
            .iter()
            .find(|p| matches!(p, Ty::Payload(x) if x.name == name))
        {
            return Some(*p);
        }
        if let Some(s) = self.structs.iter().find(|s| s.name == name) {
            return Some(s.ty);
        }
        self.traits
            .iter()
            .position(|t| t.name == name)
            .map(|i| Ty::Trait(i as u16))
            .or_else(|| self.alias(name).map(|a| a.ty))
    }

    /// The type alias named `name` [F12].
    pub fn alias(&self, name: &str) -> Option<&AliasSig> {
        self.aliases.iter().find(|a| a.name == name)
    }

    /// The units a written type says its value carries, an alias it names
    /// spelled out first (`Critter with Stone`: `Stats`, `Brain`, `Stone`), each
    /// where it is written: an alias's at the alias's name [F12, F16]. Each once.
    pub fn with_of(&self, file: &str, t: ast::TypeRef<'_>) -> Vec<(String, TextRange)> {
        let mut out: Vec<(String, TextRange)> = Vec::new();
        if let Some(n) = t.name()
            && let Some(a) = self.alias_written(file, t)
        {
            out.extend(a.with.iter().map(|w| (w.clone(), n.range)));
        }
        for (name, range) in self.with_held(file, t) {
            if !out.iter().any(|(x, _)| *x == name) {
                out.push((name, range));
            }
        }
        out
    }

    /// The units a written type's own `with` list names, by the name the mod
    /// holds each under: a qualified one (`with beltworks.Conveyor`) by its mod's
    /// [X1].
    pub fn with_held(&self, file: &str, t: ast::TypeRef<'_>) -> Vec<(String, TextRange)> {
        let held = |module: &str, name: &str| {
            let module = self.mod_id(module);
            let ty = self.type_of_mod(module, name);
            // A trait of the mod's, held as its types are.
            match self.trait_named(ty) {
                Some(_) if self.mod_of(ty) == module => ty.to_string(),
                _ => self.unit_name("", Some(module), name),
            }
        };
        t.with_qualified()
            .into_iter()
            .map(|(module, w)| match (module, self.imported(file, &w.text)) {
                (Some(m), _) => (held(&m.text, &w.text), w.range),
                (None, Some(i)) => (held(&i.module, &i.name), w.range),
                (None, None) => (w.text.clone(), w.range),
            })
            .collect()
    }

    /// The type alias that type `t` names, as file `file` writes it.
    pub fn alias_written(&self, file: &str, t: ast::TypeRef<'_>) -> Option<&AliasSig> {
        self.alias(self.type_written(file, t)?)
    }

    /// Whether `name`, among a written type's units at `at`, came from an alias
    /// the type names: the alias's own declaration is where a wrong one is said.
    pub fn with_from_alias(&self, file: &str, t: ast::TypeRef<'_>, name: &str) -> bool {
        self.alias_written(file, t)
            .is_some_and(|a| a.with.iter().any(|w| w == name))
            && !self.with_held(file, t).iter().any(|(w, _)| w == name)
    }

    /// A written type's own name, an alias spelled out: `Entity` for `Critter`.
    pub fn written_name(&self, file: &str, t: ast::TypeRef<'_>) -> Option<String> {
        let n = t.name()?;
        Some(match self.alias_written(file, t) {
            Some(a) => a.base.clone(),
            None => n.text.clone(),
        })
    }

    /// The struct code names `name`: the mod's own before the host's of the name,
    /// which the mod's hides (`struct Body`) [X1].
    pub fn strukt(&self, name: &str) -> Option<&StructSig> {
        self.structs.iter().rev().find(|s| s.name == name)
    }

    /// The struct of type `ty`: by its type, so the host's `Body` and a mod's own
    /// `Body` are each their own.
    pub fn struct_of(&self, ty: Ty) -> Option<&StructSig> {
        let Ty::Struct(s) = ty else { return None };
        self.structs
            .iter()
            .find(|x| x.ty == ty)
            .or_else(|| self.structs.iter().find(|x| x.name == s.name))
    }

    /// Whether trait `t` is a value trait: its declaration says `value trait`, which
    /// every mod reads alike [X3; stage 41]. Any other trait is a thing found in the
    /// world.
    pub fn is_value_trait(&self, t: u16) -> bool {
        self.traits
            .get(t as usize)
            .is_some_and(|tr| tr.kind == TraitKind::Value)
    }

    /// Whether trait `t` is declared by the mod being built: not the host's, nor a
    /// dependency's.
    pub fn is_own_trait(&self, t: u16) -> bool {
        self.traits.get(t as usize).is_some_and(|tr| {
            !self.is_host_trait(t)
                && !crate::interface::Interface::is_surface(&tr.file)
                && !self.is_foreign(&tr.name)
        })
    }

    /// The mod that declares trait `t`, for messages: a dependency's by its surface,
    /// the mod being built for its own (and the host's).
    pub fn trait_mod(&self, t: u16) -> String {
        let Some(tr) = self.traits.get(t as usize) else {
            return self.module.clone();
        };
        match tr
            .file
            .strip_prefix("deps/")
            .and_then(|f| f.strip_suffix(".pta"))
        {
            Some(module) => module.to_string(),
            None => self.mod_of(&tr.name).to_string(),
        }
    }

    /// Whether type `ty` offers trait `t` [X3].
    pub fn offers(&self, ty: Ty, t: u16) -> bool {
        self.struct_of(ty).is_some_and(|s| s.traits.contains(&t))
    }

    /// A trait's name, for messages: "the engine's `Motion`" for the host's when the
    /// mod has a trait of its name.
    pub fn trait_name(&self, id: u16) -> String {
        self.traits.get(id as usize).map_or_else(
            || "?".into(),
            |t| {
                if self.shadowed.contains(&t.name) && self.is_host_trait(id) {
                    crate::diag::host_named(self.words().host(), &t.name)
                } else {
                    t.name.clone()
                }
            },
        )
    }

    /// A type's name as its own mod declares it: `Speed` of the held
    /// `beltworks.Speed` ([`Self::held_types`]). What keys and signatures spell, so
    /// both sides of a call spell the type alike [X1].
    pub fn bare(name: &str) -> &str {
        name.rsplit_once('.').map_or(name, |(_, n)| n)
    }

    /// The mod a type named `name` belongs to: a dependency's id, or the mod
    /// being built for one of its own (and for the host's, which are everyone's).
    pub fn mod_of(&self, name: &str) -> &str {
        self.origins
            .get(name)
            .map_or(self.module.as_str(), String::as_str)
    }

    /// The namespace mod `module` keys its units, parts, events, amounts and
    /// traits in: its `mod.toml`'s `namespace` when it names one, else its id, as the
    /// engine's `key_namespace()` [K1]. Its functions are still named by its id
    /// (`base-items::CoinPurse.earn`): a call is routed to a mod, and two mods may
    /// share a namespace.
    pub fn key_ns<'a>(&'a self, module: &'a str) -> &'a str {
        self.key_namespaces
            .get(module)
            .map_or(module, String::as_str)
    }

    /// The mods code may name: the mod being built and each it depends on, by id
    /// [X1, X5].
    fn nameable_mods(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.module.as_str())
            .filter(|m| !m.is_empty())
            .chain(self.deps.iter().map(String::as_str))
    }

    /// The mods a name written in code (`base_logic` in `import base_logic.Zone`,
    /// `if mod base_logic`, `base_logic.Zone`) means: the mod being built or one it
    /// depends on, by its id, where code writes a `-` of the id as `_`
    /// [the owner's decision, 2026-12-04]. Usually one or none; two when an id
    /// with `_` and one with `-` there are both nameable (`base_logic` and
    /// `base-logic`), and code can't say which.
    pub fn mods_written(&self, written: &str) -> Vec<&str> {
        // `base-logic` is written `base_logic`: byte for byte, `_` standing for `-`.
        let written_as = |id: &str| {
            id.len() == written.len()
                && id
                    .bytes()
                    .zip(written.bytes())
                    .all(|(a, b)| a == b || (a == b'-' && b == b'_'))
        };
        let mut out: Vec<&str> = self.nameable_mods().filter(|m| written_as(m)).collect();
        out.dedup();
        out
    }

    /// The id of the mod `written` names ([`Self::mods_written`]) where it names
    /// exactly one; else `written` as it is, which names no mod (or two, reported
    /// where the name is checked: [`Self::mod_named`]).
    pub fn mod_id<'a>(&'a self, written: &'a str) -> &'a str {
        match self.mods_written(written)[..] {
            [one] => one,
            _ => written,
        }
    }

    /// The mod `q` names, by id, or why it names none: P0608 when it names no mod
    /// this one depends on, P0609 when it names two ([`Self::mods_written`]), and
    /// P0233 when it names one that ships no interface, so nothing of it can be
    /// named.
    pub fn mod_named(&self, q: &patina_syntax::SyntaxToken) -> Result<&str, Box<Diagnostic>> {
        match self.mods_written(&q.text)[..] {
            [one] => match self.no_interface.get(one) {
                Some(why) => Err(Box::new(no_interface(one, why, q.range))),
                None => Ok(one),
            },
            [] => Err(Box::new(crate::items::no_dependency(self, q))),
            [a, b, ..] => Err(Box::new(Diagnostic::error(
                "P0609",
                q.range,
                format!("`{}` names both `{a}` and `{b}`, so this can't say which.", q.text),
            )
            .help(format!(
                "Code writes a `-` in a mod's id as `_`, so `{a}` and `{b}` are both `{}` here. One of the two has to be renamed for this mod to name either.",
                q.text
            )))),
        }
    }

    /// Whether a written type names the engine's own (`engine.Loot`), which the
    /// mod's type of the name hides [the owner's decision, 2026-12-04]. A mod the
    /// mod depends on called `engine` would be that mod.
    pub fn engine_qualified(&self, t: ast::TypeRef<'_>) -> bool {
        let host = self.host_qualifier();
        t.qualifier().is_some_and(|q| q.text == host) && self.mods_written(host).is_empty()
    }

    /// Whether the type named `name` came from a dependency.
    pub fn is_foreign(&self, name: &str) -> bool {
        self.origins.contains_key(name)
    }

    /// What file `file` imports as `called` [D6, X1].
    pub fn imported(&self, file: &str, called: &str) -> Option<&Import> {
        self.imports
            .iter()
            .find(|i| i.file == file && i.called == called)
    }

    /// A dependency's type, trait or unit file `file` writes `written`, named by its mod
    /// (`beltworks.Speed`): how a mod's interface names it, whose reader has none of the
    /// file's imports [X6]. None for the mod's own and the host's.
    pub fn by_its_mod(&self, file: &str, written: &str) -> Option<String> {
        let (module, name) = match self.imported(file, written) {
            Some(i) => (i.module.as_str(), i.name.as_str()),
            None => match self.origins.get(self.type_name_in(file, written)) {
                Some(m) => (m.as_str(), written),
                None => self
                    .dep_units
                    .iter()
                    .find(|(.., held)| held == written)
                    .map(|(m, n, _)| (m.as_str(), n.as_str()))?,
            },
        };
        Some(format!("{}.{name}", module.replace('-', "_")))
    }

    /// The name the mod holds a unit under, as file `file` writes it: `written`
    /// itself, a dependency's unit the file imports under that name, or one
    /// qualified by its mod (`beltworks.Conveyor`) [X1]. A name two dependencies
    /// share, written bare, is held by neither: no unit has it.
    pub fn unit_name(&self, file: &str, module: Option<&str>, written: &str) -> String {
        match module.map(|m| self.mod_id(m)) {
            Some(m) if m == self.module => written.to_string(),
            Some(m) => self
                .dep_units
                .iter()
                .find(|(dm, n, _)| dm == m && n == written)
                .map_or_else(|| format!("{m}.{written}"), |(.., held)| held.clone()),
            None => match self.imported(file, written) {
                Some(i) => {
                    let (module, name) = (i.module.clone(), i.name.clone());
                    self.unit_name("", Some(&module), &name)
                }
                None => written.to_string(),
            },
        }
    }

    /// The name the mod holds a type under, as file `file` writes it bare: what the
    /// file imports under that name; in a dependency's surface, that dependency's
    /// own type of the name; else the name itself [X1].
    pub fn type_name_in<'a>(&'a self, file: &str, written: &'a str) -> &'a str {
        if let Some(i) = self.imported(file, written) {
            let held = self.type_of_mod(&i.module, &i.name);
            if self.mod_of(held) == i.module {
                return held;
            }
        }
        if let Some(module) = self.type_files.get(file)
            && let Some(held) = self.held_types.get(&(module.clone(), written.to_string()))
        {
            return held;
        }
        written
    }

    /// The name the mod holds dependency `module`'s type `name` under:
    /// `beltworks.Speed` when the bare name is another's ([`Self::held_types`]),
    /// else `name` [X1].
    pub fn type_of_mod<'a>(&'a self, module: &str, name: &'a str) -> &'a str {
        self.held_types
            .get(&(module.to_string(), name.to_string()))
            .map_or(name, String::as_str)
    }

    /// The name the mod holds the type written `t` under, in file `file`: by its
    /// mod when qualified (`beltworks.Speed`, a `-` of the id written `_`), else as
    /// the file names it bare ([`Self::type_name_in`]) [X1].
    pub fn type_written<'a>(&'a self, file: &str, t: ast::TypeRef<'a>) -> Option<&'a str> {
        let n = t.name()?;
        Some(match t.qualifier() {
            Some(q) => self.type_of_mod(self.mod_id(&q.text), &n.text),
            None => self.type_name_in(file, &n.text),
        })
    }

    /// The type an `extend` names in file `file` (`Pos`, `one.Pos`, or what an `import`
    /// calls it), and the name the mod holds it under. None for a dependency's unit, and
    /// for a name that is no type.
    pub fn extended_type<'a>(
        &'a self,
        file: &str,
        path: &[&'a patina_syntax::SyntaxToken],
    ) -> Option<(&'a str, Ty)> {
        let (name, before) = path.split_last()?;
        let Some(q) = before.first() else {
            let held = self.type_name_in(file, &name.text);
            return Some((held, self.ty(held)?));
        };
        if q.text == self.host_qualifier() && self.mods_written(&q.text).is_empty() {
            return Some((&name.text, self.host_ty(&name.text)?));
        }
        let module = self.mod_id(&q.text);
        let held = self.type_of_mod(module, &name.text);
        (self.mod_of(held) == module).then_some(())?;
        Some((held, self.ty(held)?))
    }

    /// The trait an offer names in file `file`: `named`, after the word that qualifies it
    /// (`beltworks.Motion`; `engine.Motion`, the host's, which the mod's own of the name
    /// hides), or as the file names it bare ([`Self::type_name_in`]) [X1, X3].
    pub fn trait_written(
        &self,
        file: &str,
        qualifier: Option<&patina_syntax::SyntaxToken>,
        named: &str,
    ) -> Option<u16> {
        match qualifier {
            Some(q) if q.text == self.host_qualifier() && self.mods_written(&q.text).is_empty() => {
                self.host_trait(named)
            }
            Some(q) => {
                let module = self.mod_id(&q.text);
                let held = self.type_of_mod(module, named);
                self.trait_named(held)
                    .filter(|_| self.mod_of(held) == module)
            }
            None => self.trait_named(self.type_name_in(file, named)),
        }
    }

    /// Why no unit is called `name`, when two dependencies both have one [X1].
    pub fn unit_clash(&self, name: &str) -> Option<(&str, &str)> {
        let mut of = self
            .dep_units
            .iter()
            .filter(|(_, n, held)| n == name && *held != *n)
            .map(|(m, ..)| m.as_str());
        let a = of.next()?;
        let b = of.next()?;
        Some((a, b))
    }

    /// The conserved amount the mod holds under `held` (`Coins`, or `beltworks.Coins`
    /// when the bare name is another's too): its place in [`Self::conserved_names`].
    pub fn conserved_kind(&self, held: &str) -> Option<u16> {
        self.conserved_names
            .iter()
            .position(|a| a == held)
            .map(|i| i as u16)
    }

    /// Why no type is called `name`, when two dependencies both have one [X1].
    pub fn clash(&self, name: &str) -> Option<(&str, &str)> {
        self.clashes
            .iter()
            .find(|(n, _, _)| n == name)
            .map(|(_, a, b)| (a.as_str(), b.as_str()))
    }

    /// Whether a value of `ty` can be handed to another mod in this compiler:
    /// plain values and quantities, places, entities, enums, and structs and
    /// cases made of those [X4].
    pub fn crosses(&self, ty: Ty) -> bool {
        self.crosses_as(ty, false)
    }

    /// [`Self::crosses`], a `text` crossing too where `text` says so, alone or
    /// anywhere inside: as its message's bytes, as a `string` does [C11; X4].
    fn crosses_as(&self, ty: Ty, text: bool) -> bool {
        match ty {
            Ty::Int
            | Ty::Float
            | Ty::Bool
            | Ty::Str
            | Ty::Angle
            | Ty::Time
            | Ty::Distance
            | Ty::Speed
            | Ty::Acceleration
            | Ty::Spin
            | Ty::Rate
            | Ty::Enum(_)
            | Ty::Unit
            | Ty::Error => true,
            Ty::Text => text,
            Ty::Struct(s) => s.fields.iter().all(|(_, t)| self.crosses_as(*t, text)),
            // A case's values may hold a list or a map, in a struct (X4 batch).
            Ty::Payload(p) => p
                .cases
                .iter()
                .all(|(_, fields)| fields.iter().all(|(_, t)| self.crosses_as(*t, text))),
            // A carrier, and a placed thing, by its lasting id [K2g; base-lib-2]. A
            // handle the profile names `crossing`, by its value, which the callee's
            // run means the same thing by [O6]; another handle is one run's own. A
            // host layout that declares its `wire`, as that says, unless it is
            // unique (handed over instead, [`Self::travels`]) [areas; interop A1].
            Ty::Host(h) => {
                ty.is_carrier()
                    || h.repr == Repr::Placed
                    || h.repr
                        .layout()
                        .is_some_and(|l| l.wire.is_some() && !l.unique)
                    || (h.repr == Repr::Handle && self.handle_crosses(h.id))
            }
            // An optional of what crosses: whether it is there, then its value
            // [K2g; base-lib-2], a list or a map too (X4 batch).
            Ty::Opt(t) => self.crosses_as(*t, text),
            // A list or a map of what crosses, each side building its own rows
            // [crossmod-1]; a list of entities at an entity row's width
            // [lists-seams S1]. Not a list of items that take no bytes: a reader
            // bounds a list's items by the bytes after its length (value encoding).
            Ty::List(t) => !t.takes_no_bytes() && self.crosses_as(*t, text),
            Ty::Map(kv) => self.crosses_as(kv.0, text) && self.crosses_as(kv.1, text),
            _ => false,
        }
    }

    /// Whether the host type `id`, carried as a `handle`, is one the profile names
    /// `crossing`: its value means the same thing in every mod's run.
    fn handle_crosses(&self, id: u16) -> bool {
        self.types
            .get(id as usize)
            .is_some_and(|t| self.surface.types.crossing.contains(&t.name))
    }

    /// What a `pub fn` of a `pub` unit may take and give in a call from
    /// another mod [X4; rung 13]: what crosses, a player, an asset by its key, and
    /// a unique amount or item stack, which the callee holds from then on (unique
    /// values pass across such calls freely, X4; the stack built in ladder-on-base,
    /// C1).
    ///
    /// Structs, cases and optionals holding assets and players travel too, as an
    /// event carries them (`until: .released(@game:grapple)`) [K2g; base-lib-4].
    /// A list or a map of what crosses travels too [crossmod-1 V], and so does a list
    /// or a map of players, or keyed by them (`[Player]`, `[Player: int]`)
    /// [lists-seams S1]; an event's raise and a trait's call carry them too, since
    /// X4 (b) [the owner's decision, 2026-12-04].
    ///
    /// A `text`: its message (its key and its values) crosses as the bytes it is, and
    /// whoever tells it, the callee too, tells the caller's message, read from the
    /// caller's catalog [C11; rung 18, V]. As an argument or the result itself, and
    /// inside a struct, an optional, an enum's case, a list or a map (X4 batch).
    pub fn travels(&self, ty: Ty) -> bool {
        self.travels_as(ty, true)
    }

    /// [`Self::travels`], a `text` travelling too, alone or inside, where `text` says so.
    fn travels_as(&self, ty: Ty, text: bool) -> bool {
        // A thing as the engine's own reference to it, alone, in a list or
        // optional [lists-seams S2].
        // And a struct's trait value, by its struct's name and bytes [lists-seams S3].
        let thing = |t: Ty| matches!(t, Ty::Thing(_) | Ty::Trait(_));
        let in_rows = |t: Ty| self.crosses_as(t, text) || t.is_narrowed() || thing(t);
        self.crosses_as(ty, text)
            || self.plain_carries_as(ty, text)
            || thing(ty)
            || matches!(ty, Ty::Opt(t) if matches!(*t, Ty::Thing(_)))
            || matches!(ty, Ty::Conserved(_))
            || ty.is_unique_host()
            || matches!(ty, Ty::List(t) if in_rows(*t) && !t.takes_no_bytes())
            || matches!(ty, Ty::Map(kv) if in_rows(kv.0) && in_rows(kv.1))
            // Such a list or map that may be missing (X4 batch).
            || matches!(ty, Ty::Opt(t) if matches!(*t, Ty::List(_) | Ty::Map(_)) && self.travels_as(*t, text))
    }

    /// Whether `ty`, an `extend`'s type, is an entity's: the receiver of a call from
    /// another mod is then the entity the call is made on [K2c; base-lib-4].
    pub fn extends_entity(ty: Ty) -> bool {
        ty.is_carrier() || matches!(ty, Ty::Host(h) if h.repr == Repr::Entity)
    }

    /// Whether another mod may call the `pub fn`s of an `extend` of `ty`, its
    /// receiver the call's first value: an entity's type [K2c]; or a value that
    /// travels as a `pub fn`'s argument does and isn't unique (a struct, a place,
    /// a number), as its bytes (X4 batch). A player isn't one yet: its `extend`
    /// would run on its body's parts, which the call doesn't lend.
    pub fn extend_receiver_crosses(&self, ty: Ty) -> bool {
        Self::extends_entity(ty) || (!ty.is_narrowed() && !ty.is_unique() && self.travels(ty))
    }

    /// Why another mod can't call `f`, a `pub fn` of a `pub` unit, if it
    /// can't [X4; rung 13].
    pub fn not_callable(&self, f: &crate::items::FnSig) -> Option<String> {
        // A failure crosses as its error's value, which undoes only the call
        // [A2, X4; crossmod-1, K2h]: what it fails with must cross too. One that
        // waits is called and waited on [crossmod-1 W].
        if let Some(t) = f.fails
            && !self.crosses(t)
        {
            return Some("what it fails with can't cross between mods".into());
        }
        // An `extend` function's `self` is its receiver, which the call carries as
        // an entity [K2c; base-lib-4].
        if let Some(p) = f
            .params
            .iter()
            .filter(|p| p.name != "self")
            .find(|p| !self.travels(p.ty))
        {
            return Some(format!("`{}` can't cross between mods", p.name));
        }
        (!self.travels(f.ret) && f.ret != Ty::Unit)
            .then(|| "what it gives back can't cross between mods".to_string())
    }

    /// Whether a unit's event can carry a value of `ty` in this compiler:
    /// what [`Self::crosses`], an asset (its key) or a player besides (`event
    /// hid(kind: Item)`, `event befriended(player: Player)`) [H2], and, as a call to a
    /// `pub fn` carries them, a list or a map, a thing and a struct's trait value
    /// [X4 (b), the owner's decision, 2026-12-04]. Not a unique value: an event is
    /// heard by every handler, and an amount or a stack is in one place at a time.
    pub fn carries(&self, ty: Ty) -> bool {
        self.carries_as(ty, false)
    }

    /// What a `pub` trait's function may take and give, its call crossing between
    /// mods: what an event carries, and a `text`, alone or inside (X4 batch).
    pub fn trait_call_carries(&self, ty: Ty) -> bool {
        self.carries_as(ty, true)
    }

    /// [`Self::carries`], a `text` carried too, alone or inside, where `text` says so.
    fn carries_as(&self, ty: Ty, text: bool) -> bool {
        !ty.is_unique() && self.travels_as(ty, text)
    }

    /// What crosses, and an asset or a player besides, alone or inside a struct, an
    /// enum's case or an optional [H2; K2g].
    fn plain_carries_as(&self, ty: Ty, text: bool) -> bool {
        match ty {
            // What a struct or a case holds is carried the same way.
            Ty::Struct(s) => {
                return s
                    .fields
                    .iter()
                    .all(|(_, t)| self.plain_carries_as(*t, text));
            }
            Ty::Payload(p) => {
                return p.cases.iter().all(|(_, fields)| {
                    fields.iter().all(|(_, t)| self.plain_carries_as(*t, text))
                });
            }
            Ty::Opt(t) => return self.plain_carries_as(*t, text),
            Ty::List(_) | Ty::Map(_) => return false,
            _ => {}
        }
        self.crosses_as(ty, text)
            || ty.is_narrowed()
            || matches!(ty, Ty::Host(h) if h.repr == Repr::Asset)
    }

    /// The asset type of asset kind `kind` (`item` to `Item`).
    /// The asset kind a type names (`prefab` for `Prefab` and `Archetype`).
    pub fn kind_of_asset_type(&self, ty: Ty) -> Option<&str> {
        let Ty::Host(h) = ty else { return None };
        if h.repr != Repr::Asset {
            return None;
        }
        self.types.get(h.id as usize)?.asset_kind.as_deref()
    }

    pub fn asset_type(&self, kind: &str) -> Option<Ty> {
        let i = self
            .types
            .iter()
            .position(|t| t.asset_kind.as_deref() == Some(kind))?;
        Some(Ty::Host(HostTy {
            id: i as u16,
            repr: Repr::Asset,
        }))
    }

    pub fn type_name(&self, id: u16) -> String {
        self.types.get(id as usize).map_or_else(
            || "?".into(),
            |t| {
                if self.shadowed.contains(&t.name) {
                    crate::diag::host_named(self.words().host(), &t.name)
                } else {
                    t.name.clone()
                }
            },
        )
    }

    pub fn enum_name(&self, id: u16) -> String {
        self.enums.get(id as usize).map_or_else(
            || "?".into(),
            |e| {
                // The host's enum, when the mod has a type of the same name.
                if self.shadowed.contains(&e.name)
                    && (id as usize) < self.host_enums.unwrap_or(self.enums.len())
                {
                    crate::diag::host_named(self.words().host(), &e.name)
                } else {
                    e.name.clone()
                }
            },
        )
    }
}

/// What a `pub` trait's function may take and give, said where P0443 refuses one,
/// in the host's words for what is held.
pub(crate) fn trait_carries(words: crate::surface::Words<'_>) -> String {
    format!(
        "A `pub` trait's functions take and give plain values, places, handles, assets, texts, enums, structs of those, lists and maps of them, things, a struct's trait value, and any of them that may be missing; not {}, which stay in one place at a time.",
        words.noun("held")
    )
}

/// What an event may carry, said where P0511 refuses a value, in the host's words
/// for what is held.
pub(crate) fn event_carries(words: crate::surface::Words<'_>) -> String {
    format!(
        "An event carries plain values, places, handles, assets, enums, structs of those, lists and maps of them, things, a struct's trait value, and any of them that may be missing; not a `text`, nor {}, which stay in one place at a time.",
        words.noun("held")
    )
}

/// The type a trait's signature writes (a function's parameter or result, an
/// event's value), as a unit's function would read it: a list, a map, an
/// optional, a thing or a struct's trait value too [X4 (b)]. What names no type is
/// [`Ty::Error`], said where it is written.
fn signature_type(prelude: &HostPrelude, file: &str, t: Option<ast::TypeRef<'_>>) -> Ty {
    let Some(t) = t else { return Ty::Error };
    let conserved = prelude.conserved_names.clone();
    crate::items::written_type_in(prelude, file, &conserved, t, &mut Vec::new())
        .unwrap_or(Ty::Error)
}

/// The `//` comment lines just above `range` in `src`, joined.
fn doc_above(src: &str, range: TextRange) -> String {
    let before = &src[..range.start as usize];
    let mut lines: Vec<&str> = Vec::new();
    for line in before
        .lines()
        .rev()
        .skip(usize::from(!before.ends_with('\n')))
    {
        let t = line.trim();
        if let Some(c) = t.strip_prefix("//") {
            lines.push(c.trim());
        } else {
            break;
        }
    }
    lines.reverse();
    lines.join(" ")
}

impl HostPrelude {
    /// The host's words, read through its surface profile ([`crate::surface`]).
    pub fn words(&self) -> crate::surface::Words<'_> {
        crate::surface::Words(&self.surface)
    }

    /// The qualifier that names the host's own type where the mod's type of the name
    /// hides it: Manifold's `engine.Loot.roll(…)` under the mod's `struct Loot` [the
    /// owner's decision, 2026-12-04]. The profile's `host` word.
    pub fn host_qualifier(&self) -> &str {
        self.words().host().qualifier
    }
}

/// The events the host's profile declares (`surface.events`), as host events of
/// the prelude: what `host event knock(times: int)` would declare, beside any the
/// prelude declares itself. A value whose type the prelude doesn't name is the
/// host's mistake, said as a diagnostic.
fn surface_events(p: &mut HostPrelude, diags: &mut Vec<Diagnostic>) {
    let events = p.surface.events.clone();
    let mut next = p
        .all_members()
        .map(|m| m.id.0)
        .chain(p.events.iter().map(|e| e.id.0))
        .max()
        .unwrap_or(0)
        + 1;
    for (name, decl) in &events {
        if p.event(name).is_some() {
            continue;
        }
        let mut params = Vec::new();
        for (value, ty) in &decl.values {
            match p.ty(ty) {
                Some(t) => params.push(ParamSig {
                    name: value.clone(),
                    ty: t,
                    default: None,
                    look: false,
                }),
                None => diags.push(Diagnostic::error(
                    "P0201",
                    TextRange::default(),
                    format!("host.json: the event `{name}`'s value `{value}` is of a type `{ty}` the prelude doesn't name"),
                )),
            }
        }
        p.events.push(HostEventSig {
            name: name.clone(),
            params,
            target: Some(name.clone()),
            id: BindingId(next),
            doc: String::new(),
        });
        next += 1;
    }
}

/// P0233 at `at`, a use of dependency `module`'s names, which ships no interface:
/// `why` is the host's help ([`crate::Interface::missing`]).
pub fn no_interface(module: &str, why: &str, at: TextRange) -> Diagnostic {
    let help = if why.is_empty() {
        "it was built by a toolchain that writes no interface; rebuild it with one that does"
            .to_string()
    } else {
        why.to_string()
    };
    Diagnostic::error(
        "P0233",
        at,
        format!(
            "`{module}` ships no interface for Patina to read, so nothing of it can be named here"
        ),
    )
    .help(help)
}

/// Read a prelude, in the words of the host's `surface` profile. Mistakes in it are
/// the host's, reported as diagnostics.
pub fn read(src: &str, surface: &patina_host::SurfaceProfile) -> (HostPrelude, Vec<Diagnostic>) {
    let parse = parse_file(src);
    let mut diags: Vec<Diagnostic> = parse
        .errors
        .iter()
        .map(|e| Diagnostic::error(e.code, e.range, e.message.clone()))
        .collect();
    let mut p = HostPrelude {
        surface: surface.clone(),
        ..HostPrelude::default()
    };
    let Some(sf) = ast::SourceFile::cast(&parse.tree) else {
        return (p, diags);
    };
    // Types and enums first, so signatures can name them in any order.
    for item in sf.host_items() {
        if item.kind() != Some(HostKind::Type) {
            continue;
        }
        let names = item.names();
        let Some(name) = names.first() else { continue };
        // The host's word for a representation, as its profile maps it, or the
        // representation's own name.
        let word = names.get(1).map(|t| t.text.as_str());
        let repr = word.and_then(|w| Repr::of(w, surface.types.reprs.get(w)));
        let Some(repr) = repr else {
            diags.push(Diagnostic::error(
                "P0801",
                item.range(),
                format!(
                    "a host type is `asset(kind)`, `entity` or `part`, not {}",
                    word.unwrap_or("nothing")
                ),
            ));
            continue;
        };
        let asset_kind = (repr == Repr::Asset)
            .then(|| names.get(2).map(|t| t.text.clone()))
            .flatten();
        p.types.push(HostTypeSig {
            name: name.text.clone(),
            repr,
            asset_kind,
        });
    }
    // The handles and the clock's type the host's profile builds in, after its
    // prelude's types so theirs keep their numbers.
    for (name, role) in &surface.types.handles {
        let role = match role {
            patina_host::types::HandleRole::Carrier => Repr::Carrier,
            patina_host::types::HandleRole::Narrowed => Repr::Narrowed,
        };
        p.types.push(HostTypeSig {
            name: name.clone(),
            repr: Repr::named(role, name),
            asset_kind: None,
        });
    }
    if let Some(clock) = &surface.types.clock {
        p.types.push(HostTypeSig {
            name: clock.clone(),
            repr: Repr::named(Repr::Clock, clock),
            asset_kind: None,
        });
    }
    // Enums, structs and traits: shared with the mod's files.
    for (_, d) in declare_types(&mut p, &[("", &parse.tree)]) {
        diags.push(d);
    }
    let mut next_id = 1u32;
    for item in sf.host_items() {
        let Some(kind) = item.kind() else { continue };
        if kind == HostKind::Type {
            continue;
        }
        let names = item.names();
        let doc = doc_above(src, item.range());
        let target = item.target();
        let ty_of = |t: Option<ast::TypeRef<'_>>, diags: &mut Vec<Diagnostic>| -> Ty {
            match t {
                Some(t) => prelude_type(&p, t, diags),
                None => Ty::Unit,
            }
        };
        let mut params = Vec::new();
        for param in item.params() {
            let Some(pn) = param.name() else { continue };
            let ty = ty_of(param.ty(), &mut diags);
            // A default is an enum case: `as: Style = .chat`, `until: Until = .itself`.
            // Or nothing, for a value that may be missing: `owner: Player? = none`.
            // Or a bool: `drops: bool = true`. Anything else is written as a field's
            // default is (a number with its unit, text, `[]`, a list written out, `[:]`),
            // and one this compiler can't take is an error here, never a parameter
            // silently without its default.
            let default = param.default().and_then(|d| match (d.kind(), ty) {
                // The parameter's type is reported already: one error, not a second
                // about its default.
                _ if ty.is_error() => None,
                (ast::ExprKind::Name(n), Ty::Opt(_)) if n.text == "none" => {
                    Some(crate::items::Const::None)
                }
                (ast::ExprKind::Literal(t), Ty::Bool) if t.text == "true" || t.text == "false" => {
                    Some(crate::items::Const::Bool(t.text == "true"))
                }
                (ast::ExprKind::DotCase(Some(c)), Ty::Enum(e)) => {
                    let case = p.enums[e as usize].cases.iter().position(|x| *x == c.text);
                    if case.is_none() {
                        diags.push(Diagnostic::error(
                            "P0409",
                            c.range,
                            format!("`{}` has no case `{}`", p.enums[e as usize].name, c.text),
                        ));
                    }
                    case.map(|i| crate::items::Const::Enum(e, i as u16))
                }
                (ast::ExprKind::DotCase(Some(c)), Ty::Payload(pl)) => {
                    let case = pl.case(&c.text).filter(|i| pl.cases[*i].1.is_empty());
                    if case.is_none() {
                        diags.push(
                            Diagnostic::error(
                                "P0409",
                                c.range,
                                format!(
                                    "`.{}` is not a case of this type that carries nothing",
                                    c.text
                                ),
                            )
                            .help("a parameter's default is a case written without values"),
                        );
                    }
                    case.map(|i| crate::items::Const::Case(i as u16, Vec::new()))
                }
                // Any other default (a number, text, `[]`, `[:]`, a list) as a field's is: one
                // the compiler can't take is an error where the prelude writes it.
                _ => field_default(d, &pn.text, ty, &p, "", &mut diags),
            });
            params.push(ParamSig {
                name: pn.text.clone(),
                ty,
                default,
                look: param.look().is_some(),
            });
        }
        let id = BindingId(next_id);
        next_id += 1;
        if kind == HostKind::Event {
            if names.is_empty() {
                continue;
            }
            // `entity.motion.ended`: an event named in several words.
            let name: Vec<&str> = names.iter().map(|t| t.text.as_str()).collect();
            p.events.push(HostEventSig {
                name: name.join("."),
                params,
                target,
                id,
                doc,
            });
            continue;
        }
        // A value named on its own: `host let world: World`.
        if !item.has_receiver()
            && kind == HostKind::Let
            && let Some(name) = names.first()
        {
            let result = ty_of(item.ty(), &mut diags);
            p.globals.push(HostMember {
                receiver: Ty::Unit,
                name: name.text.clone(),
                kind: MemberKind::Let,
                params,
                result,
                target,
                id,
                doc,
                rollback: RollbackUse::Authority,
                fails: None,
                reads: false,
                pending: false,
                local_side: false,
                needs: Vec::new(),
            });
            continue;
        }
        let (receiver, name) = match (item.has_receiver(), names.as_slice()) {
            (true, [r, n, ..]) => (r, n),
            _ => {
                diags.push(Diagnostic::error(
                    "P0803",
                    item.range(),
                    "a host function or field names its receiver: `Player.tell`",
                ));
                continue;
            }
        };
        let Some(receiver_ty) = p.ty(&receiver.text) else {
            diags.push(Diagnostic::error(
                "P0802",
                receiver.range,
                format!("the prelude names no type `{}`", receiver.text),
            ));
            continue;
        };
        let mut result = ty_of(item.ty(), &mut diags);
        if kind == HostKind::Set {
            // Its value is its one parameter.
            params = vec![ParamSig {
                name: name.text.clone(),
                ty: result,
                default: None,
                look: false,
            }];
            result = Ty::Unit;
        }
        let fails = item.fails().map(|t| ty_of(Some(t), &mut diags));
        let needs = item.needs().into_iter().filter_map(|(node, when)| {
            let when = match when {
                None => None,
                Some(w) => match params.iter().position(|p| p.name == w.text) {
                    Some(i) => Some(i),
                    None => {
                        diags.push(Diagnostic::error(
                            "P0823",
                            w.range,
                            format!(
                                "`needs … when {}` names no parameter of this host function",
                                w.text
                            ),
                        ));
                        return None;
                    }
                },
            };
            Some(HostNeeds { node, when })
        });
        let needs: Vec<HostNeeds> = needs.collect();
        p.members.push(HostMember {
            receiver: receiver_ty,
            name: name.text.clone(),
            kind: match kind {
                HostKind::Let => MemberKind::Let,
                HostKind::Set => MemberKind::Set,
                _ => MemberKind::Fn,
            },
            params,
            result,
            target,
            id,
            doc,
            rollback: RollbackUse::Authority,
            fails,
            reads: false,
            pending: false,
            local_side: false,
            needs,
        });
    }
    surface_events(&mut p, &mut diags);
    // Everything declared so far is the host's own: a mod's types come after.
    p.host_enums = Some(p.enums.len());
    p.host_payloads = Some(p.payloads.len());
    p.host_structs = Some(p.structs.len());
    p.host_traits = Some(p.traits.len());
    (p, diags)
}

/// Declare the enums, structs and traits of `files` (each `(path, tree)`) into
/// `prelude`, after its own: plain enums first, then the enums whose cases carry
/// values and the structs, each once every type it names is known (so they may
/// name each other in any order, but never themselves), then the traits and what
/// each struct offers, then the type aliases. An alias's name is known before any
/// struct's field is read, and a field naming one reads it spelled out, so a struct
/// and an alias may name each other in any order too [F12, F16]. Each diagnostic
/// comes with the path of its file.
pub fn declare_types(
    prelude: &mut HostPrelude,
    files: &[(&str, &patina_syntax::SyntaxNode)],
) -> Vec<(String, Diagnostic)> {
    let files: Vec<TypeFile<'_>> = files
        .iter()
        .map(|(path, tree)| TypeFile {
            path,
            tree,
            origin: None,
        })
        .collect();
    declare_types_from(prelude, &files)
}

/// A file whose types are declared: one of the mod's own, or the `pub` surface of
/// a dependency ([`crate::interface::Interface`]), which says whose it is.
#[derive(Clone, Copy)]
pub struct TypeFile<'a> {
    pub path: &'a str,
    pub tree: &'a patina_syntax::SyntaxNode,
    /// The dependency this is the surface of; none for the mod's own files.
    pub origin: Option<&'a str>,
}

/// P0436: struct `name` offers trait `t`, a trait of things, at `at`. The help says
/// where the trait is declared, and how to make it a value trait when it is the
/// mod's own.
fn offers_a_thing_trait(p: &HostPrelude, name: &str, t: u16, at: TextRange) -> Diagnostic {
    let tname = p.trait_name(t);
    let tr = &p.traits[t as usize];
    let bare = HostPrelude::bare(&tr.name);
    let d = Diagnostic::error(
        "P0436",
        at,
        format!(
            "`{name}` can't offer `{tname}`: it is a trait of things, which units offer, and a struct is a value"
        ),
    );
    if p.is_host_trait(t) {
        d.help(format!(
            "the host declares `{bare}` a trait of things; a struct offers only a `value trait`"
        ))
    } else if !p.is_own_trait(t) {
        d.help(format!(
            "`{}` declares `{bare}` a trait of things; a struct offers only a `value trait`",
            p.trait_mod(t)
        ))
    } else {
        d.help(format!(
            "declare it `value trait {bare}`: structs offer it, and what holds a `{bare}` holds a struct's value"
        ))
    }
}

/// An enum's cases written with `was` [O5; versioning-1]: each old name is no case
/// it has now (P0976) and is given once (P0977); the rest join
/// [`HostPrelude::case_were`].
fn case_renames<'a>(
    prelude: &mut HostPrelude,
    enum_name: &str,
    cases: &[String],
    nodes: impl Iterator<Item = ast::EnumCase<'a>>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for c in nodes {
        let Some(n) = c.name() else { continue };
        let mut kept = Vec::new();
        for old in c.was() {
            if cases.contains(&old.text) {
                out.push(was_is_a_name(
                    old,
                    &format!("`{enum_name}` has a case `{}` now", old.text),
                ));
            } else if seen.contains(&old.text) {
                out.push(was_twice(old));
            } else {
                seen.push(old.text.clone());
                kept.push(old.text.clone());
            }
        }
        if !kept.is_empty() {
            prelude
                .case_were
                .push((enum_name.to_string(), n.text.clone(), kept));
        }
    }
    out
}

/// P0976: a `was` names what is a name now, so a saved value of it would be
/// ambiguous.
fn was_is_a_name(old: &patina_syntax::SyntaxToken, now: &str) -> Diagnostic {
    Diagnostic::error(
        "P0976",
        old.range,
        format!("`{}` can't be an old name: {now}", old.text),
    )
    .help(
        "a `was` names what something was called in a release before, which nothing is called now",
    )
}

/// P0977: one old name given twice: a value saved under it would be two things.
fn was_twice(old: &patina_syntax::SyntaxToken) -> Diagnostic {
    Diagnostic::error(
        "P0977",
        old.range,
        format!("`{}` is given as an old name twice", old.text),
    )
    .help("a value saved under an old name becomes one thing: keep the `was` where it belongs")
}

/// The mod's type table [X1; the owner's decision, 2026-12-04]: a dependency's type,
/// or its conserved amount, whose bare name another dependency or the mod itself also
/// declares is held under its mod's name (`beltworks.Speed`)
/// ([`HostPrelude::held_types`]). The mod's code names it qualified or through an
/// `import`, and its own surface names it bare. One the host's name keeps out stays out,
/// as before. Gives the names the mod's own files declare, and each dependency's, with
/// its mod.
pub fn hold_types<'a>(
    prelude: &mut HostPrelude,
    all: &[TypeFile<'a>],
) -> (Vec<String>, Vec<(&'a str, String)>) {
    // The host's words, apart from the prelude this fills in.
    let surface = prelude.surface.clone();
    let host = Words(&surface);
    // The names the mod's own files declare: a dependency's type of the same name
    // is left out, without a word.
    let own_names: Vec<String> = all
        .iter()
        .filter(|f| f.origin.is_none())
        .filter_map(|f| ast::SourceFile::cast(f.tree))
        .flat_map(|sf| {
            sf.enums()
                .filter_map(|e| e.name())
                .chain(sf.structs().filter_map(|s| s.name()))
                .chain(sf.traits().filter_map(|t| t.name()))
                // A type alias's name is the mod's own too [F12].
                .chain(sf.type_aliases().filter_map(|a| a.name()))
                .chain(
                    host.items(sf, crate::surface::KindClass::Conserved)
                        .filter_map(|a| a.name()),
                )
                .map(|n| n.text.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    let mut dep_types: Vec<(&str, String)> = Vec::new();
    for f in all {
        let (Some(origin), Some(sf)) = (f.origin, ast::SourceFile::cast(f.tree)) else {
            continue;
        };
        prelude
            .type_files
            .insert(f.path.to_string(), origin.to_string());
        for n in sf
            .enums()
            .filter_map(|e| e.name())
            .chain(sf.structs().filter_map(|s| s.name()))
            .chain(sf.traits().filter_map(|t| t.name()))
            .chain((sf.type_aliases().filter(|a| a.is_pub())).filter_map(|a| a.name()))
            .chain(
                host.items(sf, crate::surface::KindClass::Conserved)
                    .filter_map(|a| a.name()),
            )
        {
            if !dep_types.iter().any(|(o, x)| *o == origin && *x == n.text) {
                dep_types.push((origin, n.text.clone()));
            }
        }
    }
    // The units of the mod's own and of its dependencies: a type of a dependency's by
    // one's name is no matter to code that names the unit.
    let units: Vec<(Option<&str>, String)> = all
        .iter()
        .filter_map(|f| Some((f.origin, ast::SourceFile::cast(f.tree)?)))
        .flat_map(|(origin, sf)| {
            use crate::surface::KindClass;
            [
                KindClass::Attached,
                KindClass::PerHandle,
                KindClass::PerHandleWithState,
            ]
            .into_iter()
            .flat_map(|class| host.items(sf, class).filter_map(|c| c.name()))
            .map(|n| (origin, n.text.clone()))
            .collect::<Vec<_>>()
        })
        .collect();
    for (origin, name) in &dep_types {
        let unit = |o: &Option<&str>| *o != Some(*origin);
        let other_unit = (units.iter())
            .filter(|(o, x)| x == name && unit(o))
            .find_map(|(o, x)| Some(((*o)?, x.clone())));
        let others = dep_types.iter().filter(|(o, x)| x == name && o != origin);
        let mut others = others.cloned().chain(other_unit);
        let own = own_names.contains(name) || units.iter().any(|(o, x)| o.is_none() && x == name);
        let other = others.next();
        if (own || other.is_some()) && prelude.ty(name).is_none() {
            prelude.held_types.insert(
                (origin.to_string(), name.clone()),
                format!("{origin}.{name}"),
            );
            // Two dependencies with the name, and the bare name is neither's.
            if let (Some((o, _)), false) = (&other, own)
                && prelude.clash(name).is_none()
            {
                prelude
                    .clashes
                    .push((name.clone(), origin.to_string(), o.to_string()));
            }
        }
        // Whose it is, before it is declared: an `import` of it names it by this.
        let held = prelude.type_of_mod(origin, name).to_string();
        if prelude.ty(&held).is_none() {
            (prelude.origins.entry(held)).or_insert_with(|| origin.to_string());
        }
    }
    (own_names, dep_types)
}

/// [`declare_types`], with the surfaces of the mod's dependencies among the files
/// [X1]. A dependency's types are in scope by their bare names. The mod's own
/// names win, so adding a dependency never changes existing code; a name two
/// dependencies both declare is in scope from neither ([`HostPrelude::clashes`]).
/// A dependency's own mistakes are its build's to report: nothing is said of them
/// here, but for its struct offering a trait of things (P0436), which no Patina
/// build writes, and its private names on its surface.
pub fn declare_types_from(
    prelude: &mut HostPrelude,
    all: &[TypeFile<'_>],
) -> Vec<(String, Diagnostic)> {
    use crate::ty::{PayloadTy, StructTy};
    let mut diags: Vec<(String, Diagnostic)> = Vec::new();
    // The host's words, apart from the prelude this fills in.
    let surface = prelude.surface.clone();
    let host = Words(&surface);
    let files: Vec<(&str, &patina_syntax::SyntaxNode)> =
        all.iter().map(|f| (f.path, f.tree)).collect();
    let files = &files[..];
    let origin_of = |file: &str| all.iter().find(|f| f.path == file).and_then(|f| f.origin);
    // The mod's own structs: an old name can't be one of these [Q7]. A dependency's
    // struct of the name is no matter: the mod's own names win [X1].
    let own_structs: Vec<String> = all
        .iter()
        .filter(|f| f.origin.is_none())
        .filter_map(|f| ast::SourceFile::cast(f.tree))
        .flat_map(|sf| {
            sf.structs()
                .filter_map(|s| s.name())
                .map(|n| n.text.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    let (own_names, _) = hold_types(prelude, all);
    let held_types = prelude.held_types.clone();
    // The name a file's type is declared under: held, or its own.
    let declared_as = |file: &str, name: &str| -> String {
        origin_of(file)
            .and_then(|o| held_types.get(&(o.to_string(), name.to_string())))
            .cloned()
            .unwrap_or_else(|| name.to_string())
    };
    // A type's name is its own: not one the host already has (until imports exist
    // [X1], a mod's type that took one was never looked at, without a word), and
    // declared once in the mod. A declaration under a name already taken is
    // reported and left out of everything below.
    let mut taken: Vec<(&str, &str, TextRange)> = Vec::new();
    let mut left_out: Vec<(&str, TextRange)> = Vec::new();
    for (file, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        let mut names: Vec<&patina_syntax::SyntaxToken> = sf
            .enums()
            .filter_map(|e| e.name())
            .chain(sf.structs().filter_map(|s| s.name()))
            .chain(sf.traits().filter_map(|t| t.name()))
            .collect();
        names.sort_by_key(|n| n.range.start);
        if let Some(origin) = origin_of(file) {
            for n in names {
                let earlier = taken
                    .iter()
                    .find(|(t, _, _)| *t == n.text.as_str())
                    .map(|(_, f, r)| (*f, *r));
                if held_types.contains_key(&(origin.to_string(), n.text.clone())) {
                    // Held under its mod's name ([`hold_types`]).
                } else if own_names.contains(&n.text) || prelude.ty(&n.text).is_some() {
                    left_out.push((file, n.range));
                } else if let Some((first_file, first)) = earlier {
                    left_out.push((file, n.range));
                    // Two dependencies with one name: neither is in scope.
                    if let Some(other) = origin_of(first_file).filter(|o| *o != origin) {
                        left_out.push((first_file, first));
                        if prelude.clash(&n.text).is_none() {
                            prelude.clashes.push((
                                n.text.clone(),
                                other.to_string(),
                                origin.to_string(),
                            ));
                        }
                    } else if prelude.other_toolchain.contains(origin) {
                        diags.push((
                            file.to_string(),
                            Diagnostic::error(
                                "P0404",
                                n.range,
                                format!("`{}` is declared twice", n.text),
                            ),
                        ));
                    }
                } else {
                    taken.push((n.text.as_str(), file, n.range));
                }
            }
            continue;
        }
        for n in names {
            // What already has the name, before any of the mod's types is declared:
            // a word of the language, or something of the host's.
            // A word of the language stays reserved. Anything of the host's may be
            // the mod's type's name: a host type or an enum is known by its number,
            // an enum whose cases carry values by its shape (`enum Step`) [the
            // owner's decision, 2026-11-14], and a struct or a trait (`struct
            // Body`, `trait Motion`) by its own type, the host's being
            // `engine.Body` [the owner's decisions, 2026-11-14 and 2026-12-04]. A
            // host's handle type (`Spot`, Manifold's `Entity`) is the host's too
            // [the audit's fixes, 2026-12-08]. Declared below, and noted.
            let word = Ty::builtin(&n.text).is_some();
            if !word && prelude.ty(&n.text).is_some() {
                prelude.shadowed.insert(n.text.clone());
            }
            if word {
                diags.push((
                    file.to_string(),
                    Diagnostic::error(
                        "P0404",
                        n.range,
                        format!(
                            "`{}` is one of the language's own words, so a type can't take its name",
                            n.text
                        ),
                    )
                    .help("give it another name"),
                ));
                left_out.push((file, n.range));
            } else if let Some((_, first_file, first)) =
                taken.iter().find(|(t, _, _)| *t == n.text.as_str())
            {
                let d =
                    Diagnostic::error("P0404", n.range, format!("`{}` is declared twice", n.text));
                diags.push((
                    file.to_string(),
                    if first_file == file {
                        d.label(*first, "first declared here")
                    } else {
                        d.help(format!("the first is in {first_file}"))
                    },
                ));
                left_out.push((file, n.range));
            } else {
                taken.push((n.text.as_str(), file, n.range));
            }
        }
    }
    let out = |file: &str, n: &patina_syntax::SyntaxToken| {
        left_out.iter().any(|(f, r)| *f == file && *r == n.range)
    };
    // The type aliases, each name checked against the types' before any struct's
    // field is read: a field may name one, spelled out where it is read [F12, F16].
    let alias_decls = kept_aliases(prelude, all, &taken, &mut diags);
    let alias_types: AliasTypes<'_> = alias_decls
        .iter()
        .filter_map(|d| Some((d.held.clone(), (d.file, d.item.ty()?))))
        .collect();
    // One name, one case or field: the second is an error and is left out.
    let twice = |n: &patina_syntax::SyntaxToken, owner: &str| {
        Diagnostic::error(
            "P0402",
            n.range,
            format!("`{}` already belongs to `{owner}`", n.text),
        )
    };
    // Plain enums.
    for (file, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for e in sf.enums() {
            let Some(name) = e.name() else { continue };
            if out(file, name) || e.cases().any(|c| c.params().next().is_some()) {
                continue;
            }
            let mut cases: Vec<String> = Vec::new();
            for c in e.cases().filter_map(|c| c.name()) {
                if cases.contains(&c.text) {
                    diags.push((file.to_string(), twice(c, &name.text)));
                } else {
                    cases.push(c.text.clone());
                }
            }
            let held = declared_as(file, &name.text);
            for d in case_renames(prelude, &held, &cases, e.cases()) {
                diags.push((file.to_string(), d));
            }
            prelude.enums.push(EnumSig {
                name: held,
                cases,
                public: e.is_pub(),
            });
        }
    }
    // Trait names, so a parameter can name one before its signature is read.
    let first_trait = prelude.traits.len();
    for (file, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for t in sf.traits() {
            let Some(name) = t.name() else { continue };
            if out(file, name) {
                continue;
            }
            prelude.traits.push(TraitSig {
                name: declared_as(file, &name.text),
                fns: Vec::new(),
                events: Vec::new(),
                public: t.is_pub(),
                file: file.to_string(),
                name_range: name.range,
                kind: if t.is_value() {
                    TraitKind::Value
                } else {
                    TraitKind::Thing
                },
            });
        }
    }
    // Structs and enums with values: each once all the types it names are known.
    #[derive(Clone, Copy)]
    enum Pending<'a> {
        Struct(&'a str, ast::StructItem<'a>),
        Payload(&'a str, ast::EnumItem<'a>),
    }
    /// The name of `item`, and the types it writes.
    fn parts_of<'a>(
        item: &Pending<'a>,
    ) -> (
        Option<&'a patina_syntax::SyntaxToken>,
        Vec<Option<ast::TypeRef<'a>>>,
    ) {
        match *item {
            Pending::Struct(_, s) => (s.name(), s.fields().map(|f| f.ty()).collect()),
            Pending::Payload(_, e) => (
                e.name(),
                e.cases()
                    .flat_map(|c| c.params().map(|p| p.ty()).collect::<Vec<_>>())
                    .collect(),
            ),
        }
    }
    let mut pending: Vec<Pending<'_>> = Vec::new();
    // The structs written with `was`, checked once every struct is known.
    let mut renamed_structs: Vec<(String, String, Vec<&patina_syntax::SyntaxToken>)> = Vec::new();
    // The value traits, the mod's or its dependencies' or the host's: a field of one
    // is any struct offering it (a data record's); a field of any other trait is a
    // thing found in the world, which units and blocks offer [X3; stage 41].
    let struct_offered: std::collections::BTreeSet<String> = prelude
        .traits
        .iter()
        .filter(|t| t.kind == TraitKind::Value)
        .map(|t| t.name.clone())
        .collect();
    // The host's data script type (`Script`) is a function the data names, unless
    // the mod names a type so [Q1].
    let script_name = prelude.script().map(|d| d.name.clone());
    let script_builtin = script_name.is_some()
        && !files.iter().any(|(_, tree)| {
            ast::SourceFile::cast(tree).is_some_and(|sf| {
                sf.structs()
                    .filter_map(|s| s.name())
                    .chain(sf.enums().filter_map(|e| e.name()))
                    .chain(host.items(sf, KindClass::Attached).filter_map(|c| c.name()))
                    .any(|n| Some(&n.text) == script_name.as_ref())
            })
        });
    for (file, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for e in sf.enums() {
            if e.name().is_some_and(|n| !out(file, n))
                && e.cases().any(|c| c.params().next().is_some())
            {
                pending.push(Pending::Payload(file, e));
            }
        }
        for s in sf.structs() {
            if s.name().is_some_and(|n| !out(file, n)) {
                pending.push(Pending::Struct(file, s));
            }
        }
    }
    // A struct's field may also be a list, a trait (any struct offering it, from
    // data) or a `ref` (a record's id); a field naming a type not yet known waits.
    #[allow(clippy::too_many_arguments)]
    fn resolve_field(
        p: &HostPrelude,
        file: &str,
        offered: &std::collections::BTreeSet<String>,
        script: bool,
        aliases: &AliasTypes<'_>,
        depth: usize,
        t: Option<ast::TypeRef<'_>>,
    ) -> Option<(Ty, Option<String>, bool)> {
        let t = t?;
        let wrap = |ty: Ty| if t.optional() { Ty::opt(ty) } else { ty };
        let field = |t| resolve_field(p, file, offered, script, aliases, depth, t);
        // A map whose keys a map takes and whose values hold nothing unique
        // [A5; lang-core-2].
        if t.is_map() {
            let (key, _, _) = field(t.item())?;
            let (value, r, sc) = field(t.map_value())?;
            let key_ok = matches!(key, Ty::Int | Ty::Str | Ty::Enum(_))
                || key.is_narrowed()
                || matches!(key, Ty::Host(h) if h.repr == crate::ty::Repr::Placed);
            if !key_ok || value.is_unique() {
                return None;
            }
            return Some((wrap(Ty::map(key, value)), r, sc));
        }
        if t.is_list() {
            let (inner, r, sc) = field(t.item())?;
            if matches!(inner, Ty::List(_) | Ty::Opt(_)) {
                return None;
            }
            return Some((wrap(Ty::list(inner)), r, sc));
        }
        let n = t.name()?;
        if t.is_ref() {
            return Some((wrap(Ty::Str), Some(n.text.clone()), false));
        }
        // A type alias, spelled out [F12, F16]; one that names itself, through
        // others or not, never is.
        if let Some((at_file, at)) = alias_named(p, aliases, file, t) {
            if depth >= aliases.len() {
                return None;
            }
            let (ty, r, sc) =
                resolve_field(p, at_file, offered, script, aliases, depth + 1, Some(at))?;
            if t.optional() && matches!(ty, Ty::Trait(_)) {
                return None;
            }
            return Some((wrap(ty), r, sc));
        }
        // A function data names, `Script("world.Homes.has_bed")` (the host's data
        // script type, [`HostPrelude::script`]): its name in a run [Q1]. A type of the
        // mod's of the name is that type.
        if script && p.is_script_type(&n.text) && p.ty(&n.text).is_none() {
            return Some((wrap(Ty::Str), None, true));
        }
        // `engine.Aim`: the engine's type the mod's own of the name hides [the
        // owner's decision, 2026-12-04].
        if p.engine_qualified(t) {
            return Some((wrap(p.host_ty(&n.text)?), None, false));
        }
        // A conserved amount (`price: Coins`): a struct holding one is unique
        // [A6; lang-core-4].
        // The type as the mod holds it: by its mod when qualified, a dependency's
        // own in its surface [X1].
        let named = p.type_written(file, t)?;
        if p.ty(named).is_none()
            && let Some(i) = p.conserved_kind(named)
        {
            return Some((wrap(Ty::Conserved(i)), None, false));
        }
        match p.ty(named)? {
            // A thing found in the world, kept by its lasting form [lang-core-4].
            Ty::Trait(i) if !offered.contains(named) => Some((wrap(Ty::Thing(i)), None, false)),
            Ty::Trait(i) if !t.optional() => Some((Ty::Trait(i), None, false)),
            Ty::Trait(_) => None,
            ty => Some((wrap(ty), None, false)),
        }
    }
    fn resolve(
        p: &HostPrelude,
        file: &str,
        aliases: &AliasTypes<'_>,
        depth: usize,
        t: Option<ast::TypeRef<'_>>,
    ) -> Option<Ty> {
        let t = t?;
        let n = t.name()?;
        // A type alias, spelled out [F12, F16].
        if let Some((at_file, at)) = alias_named(p, aliases, file, t) {
            if depth >= aliases.len() {
                return None;
            }
            let ty = resolve(p, at_file, aliases, depth + 1, Some(at))?;
            return Some(if t.optional() { Ty::opt(ty) } else { ty });
        }
        let found = if p.engine_qualified(t) {
            p.host_ty(&n.text)
        } else {
            p.ty(p.type_written(file, t)?)
        };
        match found? {
            Ty::Trait(_) => None,
            ty if t.optional() => Some(Ty::opt(ty)),
            ty => Some(ty),
        }
    }
    let mut forgiving = false;
    loop {
        let before = pending.len();
        let mut left = Vec::new();
        for item in pending {
            match item {
                Pending::Payload(file, e) => {
                    let mut cases: Vec<(String, Vec<(String, Ty)>)> = Vec::new();
                    // Each case's values' defaults, where it gives any [H4].
                    let mut defaults: Vec<(u16, Vec<Option<crate::items::Const>>)> = Vec::new();
                    // Each case's summed value, where it has one [rung 13, E4].
                    let mut sums: Vec<(u16, u16)> = Vec::new();
                    let mut ok = true;
                    let mut found = Vec::new();
                    let owner = e.name().map(|n| n.text.clone()).unwrap_or_default();
                    for c in e.cases() {
                        if let Some(n) = c.name()
                            && cases.iter().any(|(have, _)| *have == n.text)
                        {
                            found.push(twice(n, &owner));
                            continue;
                        }
                        let mut fields = Vec::new();
                        let mut given = Vec::new();
                        let mut summed: Option<(u16, &patina_syntax::SyntaxToken)> = None;
                        for prm in c.params() {
                            let Some(pn) = prm.name() else { continue };
                            // A range is refused at the value, the enum declared all
                            // the same (P0933), as a struct's field is.
                            if let Some(r) = range_in(prm.ty()) {
                                found.push(crate::items::range_is_no_type(r));
                                given.push(None);
                                fields.push((pn.text.clone(), Ty::Error));
                                continue;
                            }
                            match resolve(prelude, file, &alias_types, 0, prm.ty()) {
                                Some(ty) => {
                                    given.push(prm.default().and_then(|d| {
                                        field_default(d, &pn.text, ty, prelude, file, &mut found)
                                    }));
                                    if host
                                        .modifier(prm.modifiers(), ModifierClass::TickSum)
                                        .is_some()
                                    {
                                        if let Some(d) = case_sum_mistake(
                                            c.name().map_or("", |n| n.text.as_str()),
                                            pn,
                                            ty,
                                            summed.map(|(_, t)| t),
                                        ) {
                                            found.push(d);
                                        } else {
                                            summed = Some((fields.len() as u16, pn));
                                        }
                                    }
                                    fields.push((pn.text.clone(), ty));
                                }
                                None => {
                                    ok = forgiving;
                                    given.push(None);
                                    fields.push((pn.text.clone(), Ty::Error));
                                }
                            }
                        }
                        if let Some(n) = c.name() {
                            if given.iter().any(Option::is_some) {
                                defaults.push((cases.len() as u16, given));
                            }
                            if let Some((f, _)) = summed {
                                sums.push((cases.len() as u16, f));
                            }
                            cases.push((n.text.clone(), fields));
                        }
                    }
                    if ok {
                        diags.extend(found.into_iter().map(|d| (file.to_string(), d)));
                    }
                    match (ok, e.name()) {
                        (true, Some(n)) => {
                            let names: Vec<String> = cases.iter().map(|(c, _)| c.clone()).collect();
                            let held = declared_as(file, &n.text);
                            for d in case_renames(prelude, &held, &names, e.cases()) {
                                diags.push((file.to_string(), d));
                            }
                            let ty = Ty::payload(PayloadTy { name: held, cases });
                            prelude.payloads.push(ty);
                            for (case, given) in defaults {
                                prelude.case_defaults.push((ty, case, given));
                            }
                            for (case, field) in sums {
                                prelude.case_sums.push((ty, case, field));
                            }
                        }
                        (true, None) => {}
                        (false, _) => left.push(item),
                    }
                }
                Pending::Struct(file, s) => {
                    let mut fields = Vec::new();
                    let mut defaults = Vec::new();
                    let mut broken = Vec::new();
                    let mut field_ranges = Vec::new();
                    let mut refs = Vec::new();
                    let mut scripts = Vec::new();
                    let mut any_of = Vec::new();
                    let mut ok = true;
                    // Kept until the struct is declared: it may be read again once
                    // a type it names is known.
                    let mut found = Vec::new();
                    let owner = s.name().map(|n| n.text.clone()).unwrap_or_default();
                    for f in s.fields() {
                        let Some(fname) = f.name() else { continue };
                        if fields
                            .iter()
                            .any(|(have, _): &(String, Ty)| *have == fname.text)
                        {
                            found.push(twice(fname, &owner));
                            continue;
                        }
                        // `level: 1..10` is refused at the range, and the struct is
                        // declared all the same, the field of no type: what uses it
                        // says nothing more of it (P0933).
                        let range = range_in(f.ty());
                        let unread = forgiving
                            && resolve_field(
                                prelude,
                                file,
                                &struct_offered,
                                script_builtin,
                                &alias_types,
                                0,
                                f.ty(),
                            )
                            .is_none();
                        if range.is_some() || unread {
                            found.extend(range.map(crate::items::range_is_no_type));
                            broken.push(false);
                            defaults.push(None);
                            field_ranges.push(f.ty().map_or(fname.range, |t| t.range()));
                            any_of.push(false);
                            fields.push((fname.text.clone(), Ty::Error));
                            refs.push(None);
                            scripts.push(false);
                            continue;
                        }
                        match resolve_field(
                            prelude,
                            file,
                            &struct_offered,
                            script_builtin,
                            &alias_types,
                            0,
                            f.ty(),
                        ) {
                            Some((ty, r, sc)) => {
                                let default = f.default().and_then(|d| {
                                    field_default(d, &fname.text, ty, prelude, file, &mut found)
                                });
                                broken.push(f.default().is_some() && default.is_none());
                                defaults.push(default);
                                field_ranges.push(f.ty().map_or(fname.range, |t| t.range()));
                                // `any` marks a list of `ref`s, of which one is
                                // enough [Q39].
                                let any = host.marked(f.modifiers(), ModifierClass::RefWayOut);
                                if let Some(word) = any
                                    && (r.is_none() || !matches!(ty, Ty::List(_)))
                                {
                                    found.push(
                                        Diagnostic::error(
                                            "P0631",
                                            word.range,
                                            format!(
                                                "`{}` marks a list of `ref`s, and `{}` isn't one",
                                                word.text, fname.text
                                            ),
                                        )
                                        .help(
                                            "`any requires_any: [ref Quest]`: one of the records it names is enough",
                                        ),
                                    );
                                }
                                any_of.push(any.is_some() && r.is_some());
                                fields.push((fname.text.clone(), ty));
                                refs.push(r);
                                scripts.push(sc);
                            }
                            None => ok = false,
                        }
                    }
                    if ok && s.name().is_some() {
                        diags.extend(found.into_iter().map(|d| (file.to_string(), d)));
                    }
                    match (ok, s.name()) {
                        (true, Some(n)) => {
                            let held = declared_as(file, &n.text);
                            let ty = Ty::strukt(StructTy {
                                name: held.clone(),
                                fields,
                                unique: host
                                    .modifier(s.modifiers(), ModifierClass::Affine)
                                    .is_some(),
                                host: prelude.host_structs.is_none(),
                            });
                            let was = s.was();
                            if !was.is_empty() {
                                renamed_structs.push((file.to_string(), held.clone(), was));
                            }
                            prelude.structs.push(StructSig {
                                name: held,
                                ty,
                                defaults,
                                broken,
                                field_ranges,
                                traits: Vec::new(),
                                public: s.is_pub(),
                                file: file.to_string(),
                                name_range: n.range,
                                refs,
                                scripts,
                                any_of,
                            });
                        }
                        (true, None) => {}
                        (false, _) => left.push(item),
                    }
                }
            }
        }
        pending = left;
        if pending.is_empty() || forgiving {
            break;
        }
        if pending.len() < before {
            continue;
        }
        // What is left names a type that doesn't exist, a trait, or itself.
        let names_of = |item: &Pending<'_>| -> (String, Vec<String>) {
            let (name, types) = parts_of(item);
            let named = types.into_iter().flatten().filter_map(|mut t| {
                while let Some(inner) = t.is_list().then(|| t.item()).flatten() {
                    t = inner;
                }
                t.name().map(|n| n.text.clone())
            });
            let named = named.collect();
            (name.map(|n| n.text.clone()).unwrap_or_default(), named)
        };
        let mut left: std::collections::BTreeMap<String, Vec<String>> =
            pending.iter().map(names_of).collect();
        // An alias holds what it names: a struct may hold itself through one.
        for (alias, (_, t)) in &alias_types {
            let mut leaves = Vec::new();
            leaf_types(Some(*t), &mut leaves);
            let named = leaves.iter().filter_map(|t| Some(t.name()?.text.clone()));
            left.entry(alias.clone()).or_insert_with(|| named.collect());
        }
        // Whether `from`, which is left too, holds `to` by what it holds.
        let holds = |from: &str, to: &str| {
            let mut seen: Vec<&str> = vec![from];
            let mut at = 0;
            while let Some(n) = seen.get(at).copied() {
                at += 1;
                for next in left.get(n).into_iter().flatten() {
                    if next == to {
                        return true;
                    }
                    if left.contains_key(next) && !seen.contains(&next.as_str()) {
                        seen.push(next);
                    }
                }
            }
            false
        };
        'items: for item in &pending {
            let file = match *item {
                Pending::Struct(file, _) | Pending::Payload(file, _) => file,
            };
            let (name, types) = parts_of(item);
            let owner = name.map(|n| n.text.clone()).unwrap_or_default();
            let is_struct = matches!(item, Pending::Struct(..));
            let told = diags.len();
            // Whether this compiler holds what `t` writes, once what it names is known.
            let held = |t: Option<ast::TypeRef<'_>>| {
                if is_struct {
                    resolve_field(
                        prelude,
                        file,
                        &struct_offered,
                        script_builtin,
                        &alias_types,
                        0,
                        t,
                    )
                    .is_some()
                } else {
                    resolve(prelude, file, &alias_types, 0, t).is_some()
                }
            };
            for t in types.iter().copied() {
                let whole = t;
                if held(whole) {
                    continue;
                }
                // What a list holds is what is looked for: `[Quest]` waits on `Quest`.
                let mut t = t;
                let mut lists = 0;
                while let Some(inner) = t.filter(|t| t.is_list()).and_then(|t| t.item()) {
                    t = Some(inner);
                    lists += 1;
                }
                // A map a struct's field holds, where it is what can't be held.
                if let Some(m) = t.filter(|t| t.is_map() && is_struct) {
                    diags.push((
                    file.to_string(),
                    Diagnostic::error(
                        "P0201",
                        m.range(),
                        format!(
                            "a struct's field can be a map whose keys are {} and whose values hold nothing unique",
                            crate::items::map_keys_said(prelude)
                        ),
                    ),
                ));
                    break;
                }
                if is_struct
                    && lists > 1
                    && let Some(t) = t
                {
                    {
                        diags.push((
                        file.to_string(),
                        Diagnostic::error(
                            "P0201",
                            t.range(),
                            "a struct's field can be a list, but not a list of lists, in this compiler",
                        ),
                    ));
                        break;
                    }
                }
                if is_struct && t.is_some_and(|t| t.is_ref()) {
                    continue;
                }
                let Some(n) = t.and_then(|t| t.name()) else {
                    continue;
                };
                // A type alias: where what it names is wrong, that is said at the alias;
                // where it isn't, this can't hold what the alias spells out.
                if let Some(at) = t.and_then(|t| alias_named(prelude, &alias_types, file, t)) {
                    if holds(&n.text, &owner) {
                        diags.push((
                            file.to_string(),
                            Diagnostic::error(
                                "P0201",
                                n.range,
                                format!(
                                    "`{owner}` can't hold itself, and the `{}` in it holds one",
                                    n.text
                                ),
                            ),
                        ));
                        break;
                    }
                    if alias_broken(prelude, &alias_types, at, 0) {
                        continue;
                    }
                    let (at_range, shown) = match whole {
                        Some(w) => (w.range(), w.syntax().text().trim().to_string()),
                        None => (n.range, n.text.clone()),
                    };
                    diags.push((
                        file.to_string(),
                        Diagnostic::error(
                            "P0201",
                            at_range,
                            format!(
                                "{} can't be `{shown}` in this compiler: `{}` is `{}`",
                                if is_struct {
                                    "a struct's field"
                                } else {
                                    "a case's value"
                                },
                                n.text,
                                at.1.syntax().text().trim(),
                            ),
                        ),
                    ));
                    break;
                }
                let msg = match prelude.ty(&n.text) {
                    Some(Ty::Trait(_)) if is_struct => format!(
                        "a field that may be missing can't be a trait in this compiler: `{}` names any struct that offers it",
                        n.text
                    ),
                    Some(Ty::Trait(_)) => format!(
                        "a field can't be a trait in this compiler yet: name a struct that offers `{}`",
                        n.text
                    ),
                    Some(_) if n.text != owner => continue,
                    _ if n.text == owner => format!("`{owner}` can't hold itself"),
                    _ if holds(&n.text, &owner) => {
                        format!(
                            "`{owner}` can't hold itself, and the `{}` in it holds one",
                            n.text
                        )
                    }
                    // Declared, and left for a mistake of its own, which is said there.
                    _ if left.contains_key(&n.text) => continue 'items,
                    _ => format!("there is no type `{}`", n.text),
                };
                diags.push((file.to_string(), Diagnostic::error("P0201", n.range, msg)));
                break;
            }
            // Nothing above is the reason: say it at the first field this compiler can't
            // hold, so no struct or enum is ever left out unsaid. A field of no type is a
            // syntax error, said already.
            if diags.len() == told {
                if types.iter().any(Option::is_none) {
                    continue;
                }
                let at = types.iter().flatten().find(|t| !held(Some(**t)));
                let (range, msg) = match at {
                    Some(t) => (
                        t.range(),
                        format!(
                            "{} can't be `{}` in this compiler",
                            if is_struct {
                                "a struct's field"
                            } else {
                                "a case's value"
                            },
                            t.syntax().text().trim()
                        ),
                    ),
                    None => (
                        name.map_or_else(TextRange::default, |n| n.range),
                        format!("`{owner}` can't be declared in this compiler"),
                    ),
                };
                diags.push((file.to_string(), Diagnostic::error("P0201", range, msg)));
            }
        }
        // Each is declared all the same, what couldn't be read of no type: its uses are
        // no mistakes of their own.
        forgiving = true;
    }
    // A struct's old names [Q7; versioning-1]: none a struct has now, none twice.
    let mut taken: Vec<String> = Vec::new();
    for (file, name, was) in renamed_structs {
        let mut kept = Vec::new();
        for old in was {
            let d = if own_structs.contains(&old.text) {
                Some(was_is_a_name(
                    old,
                    &format!("a struct is named `{}` now", old.text),
                ))
            } else if taken.contains(&old.text) {
                Some(was_twice(old))
            } else {
                None
            };
            match d {
                Some(d) => diags.push((file.clone(), d)),
                None => {
                    taken.push(old.text.clone());
                    kept.push(old.text.clone());
                }
            }
        }
        if !kept.is_empty() {
            prelude.struct_were.push((name, kept));
        }
    }
    // What each struct offers, before the traits' signatures [X3]. A dependency's
    // struct offering a trait of things is told at its declaration in the surface,
    // whoever wrote it, as [`private_on_surfaces`] tells what a surface can't hold.
    let mut surface_offers: Vec<(String, Diagnostic)> = Vec::new();
    for (file, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for s in sf.structs() {
            let Some(name) = s.name() else { continue };
            if out(file, name) {
                continue;
            }
            let mut offered = Vec::new();
            for (q, t) in s.traits_qualified() {
                let found = prelude.trait_written(file, q, &t.text);
                match found {
                    // Only a value trait is a struct's to offer: a trait of things
                    // holds things wherever it is held, so a struct's value would
                    // never be held as it [stage 41].
                    Some(i) if !prelude.is_value_trait(i) => {
                        let told = match origin_of(file) {
                            Some(_) => &mut surface_offers,
                            None => &mut diags,
                        };
                        told.push((
                            file.to_string(),
                            offers_a_thing_trait(prelude, &name.text, i, t.range),
                        ));
                        // Kept as offered, so its functions aren't refused again
                        // for offering nothing.
                        offered.push(i);
                    }
                    Some(i) => offered.push(i),
                    // A dependency's struct offering a trait of a mod this one doesn't
                    // depend on: it offers nothing this mod can name (K1c).
                    None if origin_of(file)
                        .is_some_and(|m| !prelude.other_toolchain.contains(m)) => {}
                    None => diags.push((
                        file.to_string(),
                        Diagnostic::error(
                            "P0421",
                            t.range,
                            format!("there is no trait `{}`", t.text),
                        ),
                    )),
                }
            }
            let held = declared_as(file, &name.text);
            if let Some(sig) = prelude.structs.iter_mut().rev().find(|x| x.name == held) {
                sig.traits = offered;
            }
        }
    }
    // Trait signatures.
    let mut k = first_trait;
    for (file, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for t in sf.traits() {
            if t.name().is_none_or(|n| out(file, n)) {
                continue;
            }
            let mut fns: Vec<TraitFn> = Vec::new();
            // What its signatures' types say, at the trait: a type that names
            // nothing, or a range, would otherwise leave its place of no type
            // unsaid (P0201, P0933).
            let mut found = Vec::new();
            let conserved = prelude.conserved_names.clone();
            let mut sig_type = |t: Option<ast::TypeRef<'_>>| match t {
                None => Ty::Error,
                Some(t) => crate::items::written_type_in(prelude, file, &conserved, t, &mut found)
                    .unwrap_or(Ty::Error),
            };
            for f in t.fns() {
                let Some(name) = f.name() else { continue };
                // One name, one function: the second is an error and is left out.
                if fns.iter().any(|x| x.name == name.text) {
                    if let Some(tn) = t.name() {
                        diags.push((file.to_string(), twice(name, &tn.text)));
                    }
                    continue;
                }
                let params: Vec<(String, Ty)> = f
                    .params()
                    .filter_map(|prm| {
                        let pn = prm.name()?;
                        Some((pn.text.clone(), sig_type(prm.ty())))
                    })
                    .collect();
                let mut said = Vec::new();
                let defaults = (f.params().filter(|prm| prm.name().is_some()))
                    .zip(&params)
                    .map(|(prm, (_, ty))| {
                        let d = prm.default().filter(|_| !ty.is_error())?;
                        crate::items::param_default(d, *ty, prelude, file, &mut said)
                    })
                    .collect();
                diags.extend(said.into_iter().map(|d| (file.to_string(), d)));
                let ret = match f.ret() {
                    None => Ty::Unit,
                    Some(r) => sig_type(Some(r)),
                };
                if f.fails().is_some() {
                    sig_type(f.fails());
                }
                fns.push(TraitFn {
                    name: name.text.clone(),
                    params,
                    defaults,
                    ret,
                    fails: f
                        .fails()
                        .and_then(|t| resolve(prelude, file, &alias_types, 0, Some(t))),
                    // Its code, in the mod that declares it; a dependency's surface
                    // marks it `@default` instead (stage 39).
                    has_default: f.body().is_some()
                        || f.arrow_value().is_some()
                        || crate::interface::marks::words(f.syntax())
                            .iter()
                            .any(|w| w == crate::interface::marks::DEFAULT),
                    acts: f.acts(),
                    doc: ast::doc_before(t.0, f.0),
                });
            }
            let events = t
                .events()
                .filter_map(|e| {
                    let name = e.name()?.text.clone();
                    let params = e
                        .params()
                        .filter_map(|p| {
                            let pn = p.name()?;
                            Some((pn.text.clone(), sig_type(p.ty())))
                        })
                        .collect();
                    Some(TraitEvent { name, params })
                })
                .collect();
            diags.extend(found.into_iter().map(|d| (file.to_string(), d)));
            if let Some(tname) = t.name() {
                let types = value_types(prelude, file, files);
                for f in t.fns() {
                    default_uses(t, f, &tname.text, file, &types, &mut diags);
                }
            }
            if let Some(sig) = prelude.traits.get_mut(k) {
                sig.fns = fns;
                sig.events = events;
            }
            k += 1;
        }
    }
    // Whose each dependency's type is, and which of the mod's own are `pub`.
    for (file, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        let origin = origin_of(file);
        if origin.is_some() {
            deprecations(sf, host, &mut prelude.deprecated);
        }
        let named = sf
            .enums()
            .filter_map(|e| Some((e.name()?, e.is_pub())))
            .chain(sf.structs().filter_map(|s| Some((s.name()?, s.is_pub()))))
            .chain(sf.traits().filter_map(|t| Some((t.name()?, t.is_pub()))));
        for (n, public) in named {
            if out(file, n) {
                continue;
            }
            match origin {
                Some(o) => {
                    prelude
                        .origins
                        .insert(declared_as(file, &n.text), o.to_string());
                }
                None if public && !file.is_empty() => {
                    prelude.publics.insert(n.text.clone());
                }
                None => {}
            }
        }
    }
    // The mod's own units that aren't `pub`: a `pub type` can't name one
    // [F12, X4; the owner's decision, 2026-12-04].
    let private_units: Vec<String> = files
        .iter()
        .filter(|(file, _)| !file.is_empty() && origin_of(file).is_none())
        .filter_map(|(_, tree)| ast::SourceFile::cast(tree))
        .flat_map(|sf| {
            host.items(sf, KindClass::Attached)
                .filter(|c| !c.is_pub())
                .filter_map(|c| c.name().map(|n| n.text.clone()))
                .collect::<Vec<_>>()
        })
        .collect();
    // The mod's own conserved kinds that aren't `pub` (`stock Coins`): a `pub`
    // signature can't name one either [X4].
    let private_kinds: Vec<String> = files
        .iter()
        .filter(|(file, _)| !file.is_empty() && origin_of(file).is_none())
        .filter_map(|(_, tree)| ast::SourceFile::cast(tree))
        .flat_map(|sf| {
            host.items(sf, KindClass::Conserved)
                .filter(|c| !c.is_pub())
                .filter_map(|c| c.name().map(|n| n.text.clone()))
                .collect::<Vec<_>>()
        })
        .collect();
    // What is `pub` is `pub` all the way down [X4], and a `pub` trait's functions
    // take and give only what this compiler can hand to another mod.
    for (file, tree) in files {
        if file.is_empty() || origin_of(file).is_some() {
            continue;
        }
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        let mut private_named =
            |owner: &str, what: &str, names: Vec<&patina_syntax::SyntaxToken>| {
                for n in names {
                    let private = (own_names.contains(&n.text)
                        && prelude.conserved_kind(&n.text).is_none()
                        && !prelude.publics.contains(&n.text))
                        || private_kinds.contains(&n.text);
                    if private {
                        diags.push((
                        file.to_string(),
                        Diagnostic::error(
                            "P0417",
                            n.range,
                            format!(
                                "`{owner}` is `pub`, and `{}` isn't: another mod couldn't say what {what}",
                                n.text
                            ),
                        )
                        .help(format!(
                            "make `{}` `pub` too: what is public is public all the way down",
                            n.text
                        )),
                    ));
                    }
                }
            };
        for s in sf.structs().filter(|s| s.is_pub()) {
            let Some(name) = s.name().filter(|n| !out(file, n)) else {
                continue;
            };
            private_named(&name.text, "it holds", names_of(s.fields().map(|f| f.ty())));
        }
        for e in sf.enums().filter(|e| e.is_pub()) {
            let Some(name) = e.name().filter(|n| !out(file, n)) else {
                continue;
            };
            private_named(
                &name.text,
                "its cases carry",
                names_of(
                    e.cases()
                        .flat_map(|c| c.params().map(|p| p.ty()).collect::<Vec<_>>()),
                ),
            );
        }
        for t in sf.traits().filter(|t| t.is_pub()) {
            let Some(name) = t.name().filter(|n| !out(file, n)) else {
                continue;
            };
            for f in t.fns() {
                let fname = f.name().map(|n| n.text.clone()).unwrap_or_default();
                let mut types: Vec<Option<ast::TypeRef<'_>>> = f.params().map(|p| p.ty()).collect();
                types.push(f.ret());
                types.push(f.fails());
                private_named(
                    &name.text,
                    &format!("`{fname}` takes and gives"),
                    names_of(types),
                );
            }
            for e in t.events() {
                let ename = e.name().map(|n| n.text.clone()).unwrap_or_default();
                private_named(
                    &name.text,
                    &format!("`{ename}` carries"),
                    names_of(e.params().map(|p| p.ty())),
                );
            }
        }
        // A `pub` unit's `pub fn`s, `pub event`s, `pub var`s and `pub let`s are
        // on the surface too, so what they take, give, carry and hold is `pub` [X4]. A
        // var with no type written is what its starting value names
        // (`pub var mood = Mood.glad`).
        for c in host.items(sf, KindClass::Attached).filter(|c| c.is_pub()) {
            let Some(cname) = c.name() else { continue };
            for m in c.members() {
                let (member, what, names) = match m {
                    ast::Member::Fn(f) if f.is_pub() => {
                        let mut types: Vec<Option<ast::TypeRef<'_>>> =
                            f.params().map(|p| p.ty()).collect();
                        types.push(f.ret());
                        types.push(f.fails());
                        (f.name(), "it takes and gives", names_of(types))
                    }
                    ast::Member::Event(e) if e.is_pub() => {
                        (e.name(), "it carries", names_of(e.params().map(|p| p.ty())))
                    }
                    ast::Member::Var(v) if v.is_pub() => {
                        let mut names = names_of([v.ty()]);
                        if v.ty().is_none() {
                            names.extend(init_type_name(v.init()));
                        }
                        (v.name(), "it holds", names)
                    }
                    ast::Member::Setting(s) if s.is_pub() => {
                        let mut names = names_of([s.ty()]);
                        if s.ty().is_none() {
                            names.extend(init_type_name(s.init()));
                        }
                        (s.name(), "it holds", names)
                    }
                    _ => continue,
                };
                let member = member.map(|n| n.text.as_str()).unwrap_or_default();
                private_named(&format!("{}.{member}", cname.text), what, names);
            }
        }
        // A `pub type` is on the surface [F12]: the types it names and the units
        // its `with` names are `pub` too, as a `pub struct`'s fields' are [the
        // owner's decision, 2026-12-04].
        let mut aliases = Vec::new();
        for a in sf.type_aliases().filter(|a| a.is_pub()) {
            let Some(name) = a.name().filter(|n| !out(file, n)) else {
                continue;
            };
            private_named(&name.text, "it names", names_of([a.ty()]));
            aliases.push((name, a.ty()));
        }
        for (name, t) in aliases {
            let mut withs = Vec::new();
            type_withs(t, &mut withs);
            for w in withs
                .into_iter()
                .filter(|w| private_units.contains(&w.text))
            {
                diags.push((
                    file.to_string(),
                    Diagnostic::error(
                        "P0417",
                        w.range,
                        format!(
                            "`{}` is `pub`, and `{}` isn't: another mod couldn't say what it names",
                            name.text, w.text
                        ),
                    )
                    .help(format!(
                        "make `{}` `pub` too: what is public is public all the way down",
                        w.text
                    )),
                ));
            }
        }
        for t in sf.traits().filter(|t| t.is_pub()) {
            if t.name().is_none_or(|n| out(file, n)) {
                continue;
            }
            for f in t.fns() {
                let written = f.params().filter_map(|p| p.ty()).chain(f.ret());
                for ty in written {
                    // A name that is no type is an error of its own. A player crosses as
                    // its lasting id, an asset as its key, and either may be missing
                    // (`T?`) [X4, rung 13]; a list, a map, a thing and a struct's trait
                    // value as a call to a `pub fn` carries them [X4 (b)].
                    let found = signature_type(prelude, file, Some(ty));
                    if found.is_error() || prelude.trait_call_carries(found) {
                        continue;
                    }
                    diags.push((
                        file.to_string(),
                        Diagnostic::error(
                            "P0443",
                            ty.range(),
                            format!(
                                "`{}` can't cross between mods in this compiler yet.",
                                ty.syntax().text().trim()
                            ),
                        )
                        .help(trait_carries(prelude.words())),
                    ));
                }
            }
        }
        // What a trait's events carry, each raise heard by whoever names the trait,
        // in any mod when it is `pub` [X3; X4 (b)].
        for t in sf.traits() {
            if t.name().is_none_or(|n| out(file, n)) {
                continue;
            }
            for e in t.events() {
                for ty in e.params().filter_map(|p| p.ty()) {
                    let found = signature_type(prelude, file, Some(ty));
                    if found.is_error() || (prelude.carries(found) && found != Ty::Unit) {
                        continue;
                    }
                    diags.push((
                        file.to_string(),
                        Diagnostic::error(
                            "P0511",
                            ty.range(),
                            format!(
                                "an event can't carry {}",
                                crate::items::a_type(prelude, found)
                            ),
                        )
                        .help(event_carries(prelude.words())),
                    ));
                }
            }
        }
    }
    data_kinds(prelude, files, &origin_of, &out, &mut diags);
    diags.extend(crate::data_traits::things_in_data(prelude));
    // The structs and enums never declared, by what their fields and values name: an
    // alias naming one may name itself through it.
    let stuck: Vec<Stuck<'_>> = pending
        .iter()
        .filter_map(|item| match *item {
            Pending::Struct(file, s) => Some((
                file,
                declared_as(file, &s.name()?.text),
                s.fields().filter_map(|f| f.ty()).collect(),
            )),
            Pending::Payload(file, e) => Some((
                file,
                declared_as(file, &e.name()?.text),
                e.cases()
                    .flat_map(|c| c.params().filter_map(|p| p.ty()).collect::<Vec<_>>())
                    .collect(),
            )),
        })
        .collect();
    declare_aliases(prelude, &alias_decls, &stuck, &mut diags);
    diags.retain(|(file, _)| origin_of(file).is_none_or(|m| prelude.other_toolchain.contains(m)));
    diags.extend(private_on_surfaces(prelude, files, origin_of));
    diags.extend(surface_offers);
    diags
}

/// A dependency's surface where what is `pub` names a type it doesn't make `pub`
/// (a dependency that doesn't compile as it is): refused, where the dependent would
/// otherwise take the call's value as nothing [X4]. Kept apart from the
/// dependency's other mistakes, which are its own and left out.
fn private_on_surfaces<'a>(
    prelude: &HostPrelude,
    files: &[(&str, &patina_syntax::SyntaxNode)],
    origin_of: impl Fn(&str) -> Option<&'a str>,
) -> Vec<(String, Diagnostic)> {
    let mut surface_diags: Vec<(String, Diagnostic)> = Vec::new();
    for (file, tree) in files {
        let Some(module) = origin_of(file) else {
            continue;
        };
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        // The types the dependency declares and doesn't make `pub`: a surface
        // another toolchain wrote may name one (P0417), where a Patina mod's own
        // build would have refused it.
        let private: Vec<String> = sf
            .structs()
            .filter(|x| !x.is_pub())
            .filter_map(|x| x.name())
            .chain(sf.enums().filter(|x| !x.is_pub()).filter_map(|x| x.name()))
            .chain(sf.traits().filter(|x| !x.is_pub()).filter_map(|x| x.name()))
            .chain(
                prelude
                    .words()
                    .items(sf, KindClass::Conserved)
                    .filter(|x| !x.is_pub())
                    .filter_map(|x| x.name()),
            )
            .map(|n| n.text.clone())
            .collect();
        // What each `pub` declaration names: whose it is (`S`, `S.f`), and the types.
        type Named<'t> = (String, Vec<Option<ast::TypeRef<'t>>>);
        let mut named: Vec<Named<'_>> = Vec::new();
        let text = |n: Option<&patina_syntax::SyntaxToken>| n.map(|n| n.text.clone());
        for s in sf.structs().filter(|s| s.is_pub()) {
            // The host's data script type is a type of a struct's field alone, so no
            // signature's reading knows it; what else the field names is read as ever.
            let mut held = Vec::new();
            for t in s.fields().map(|f| f.ty()) {
                let mut leaves = Vec::new();
                leaf_types(t, &mut leaves);
                let scripts = leaves.len();
                leaves.retain(|t| !t.name().is_some_and(|n| prelude.is_script_type(&n.text)));
                if leaves.len() == scripts {
                    held.push(t);
                } else {
                    held.extend(leaves.into_iter().map(Some));
                }
            }
            named.push((text(s.name()).unwrap_or_default(), held));
        }
        for e in sf.enums().filter(|e| e.is_pub()) {
            let carried = e
                .cases()
                .flat_map(|c| c.params().map(|p| p.ty()).collect::<Vec<_>>());
            named.push((text(e.name()).unwrap_or_default(), carried.collect()));
        }
        for a in sf.type_aliases().filter(|a| a.is_pub()) {
            // What it names is said where it is declared, but whether that is `pub`.
            if names_of([a.ty()]).iter().any(|n| private.contains(&n.text)) {
                named.push((text(a.name()).unwrap_or_default(), vec![a.ty()]));
            }
        }
        for t in sf.traits().filter(|t| t.is_pub()) {
            let owner = text(t.name()).unwrap_or_default();
            for f in t.fns() {
                let mut types: Vec<_> = f.params().map(|p| p.ty()).collect();
                types.extend([f.ret(), f.fails()]);
                named.push((
                    format!("{owner}.{}", text(f.name()).unwrap_or_default()),
                    types,
                ));
            }
            for e in t.events() {
                named.push((
                    format!("{owner}.{}", text(e.name()).unwrap_or_default()),
                    e.params().map(|p| p.ty()).collect(),
                ));
            }
        }
        for c in prelude
            .words()
            .items(sf, KindClass::Attached)
            .filter(|c| c.is_pub())
        {
            let Some(cname) = c.name() else { continue };
            for m in c.members() {
                let (member, types): (_, Vec<Option<ast::TypeRef<'_>>>) = match m {
                    ast::Member::Fn(f) if f.is_pub() => {
                        let mut types: Vec<_> = f.params().map(|p| p.ty()).collect();
                        types.extend([f.ret(), f.fails()]);
                        (f.name(), types)
                    }
                    ast::Member::Event(e) if e.is_pub() => {
                        (e.name(), e.params().map(|p| p.ty()).collect())
                    }
                    ast::Member::Var(v) if v.is_pub() => (v.name(), vec![v.ty()]),
                    _ => continue,
                };
                let member = member.map(|n| n.text.as_str()).unwrap_or_default();
                named.push((format!("{}.{member}", cname.text), types));
            }
        }
        // A mod another's `pub` declarations name types of is one this mod depends on
        // too. Said once for each; a type that is unknown for it is that one mistake.
        let mut unlisted: Vec<&str> = Vec::new();
        for (owner, types) in &named {
            for q in types.iter().flatten().flat_map(|t| qualifiers(t.syntax())) {
                if q.text == prelude.host_qualifier()
                    || !prelude.mods_written(&q.text).is_empty()
                    || unlisted.contains(&q.text.as_str())
                {
                    continue;
                }
                unlisted.push(&q.text);
                surface_diags.push((
                    file.to_string(),
                    Diagnostic::error(
                        "P0608",
                        q.range,
                        format!(
                            "`{module}`'s `{owner}` names a type of `{0}`, and this mod doesn't depend on `{0}`",
                            q.text
                        ),
                    )
                    .help(format!(
                        "what `{module}` gives may hold it: add `{}` under `[deps]` in mod.toml",
                        q.text
                    )),
                ));
            }
        }
        for (owner, types) in named {
            for t in types.into_iter().flatten() {
                let names_private = names_of([Some(t)])
                    .iter()
                    .any(|n| private.contains(&n.text));
                // A name another toolchain's surface gives no type for is said as one
                // of the mod's own files' is.
                if !names_private
                    && (!unlisted.is_empty()
                        || prelude.other_toolchain.contains(module)
                        || !signature_type(prelude, file, Some(t)).is_error())
                {
                    continue;
                }
                let written = t.syntax().text().trim().to_string();
                surface_diags.push((
                    file.to_string(),
                    Diagnostic::error(
                        "P0417",
                        t.range(),
                        format!(
                            "`{module}`'s `{owner}` is `pub`, and `{written}` isn't `pub` in `{module}`: this mod couldn't say what it is"
                        ),
                    )
                    .help(format!(
                        "`{module}` doesn't compile as it is: what is public is public all the way down, so it makes `{written}` `pub` too"
                    )),
                ));
            }
        }
    }
    surface_diags
}

/// A type alias's declaration: its file, the dependency it is from (none for the
/// mod's own), and its syntax.
struct AliasDecl<'a> {
    file: &'a str,
    origin: Option<&'a str>,
    /// What the mod holds it under: its name, or its mod's of it where another has the
    /// name too (`beltworks.Ids`) [X1].
    held: String,
    item: ast::TypeAlias<'a>,
}

/// A struct or an enum never declared: its file, its name, and the types it holds.
type Stuck<'a> = (&'a str, String, Vec<ast::TypeRef<'a>>);

/// The types a written type is made of: itself, or a list's items' and a map's keys'
/// and values'.
fn leaf_types<'a>(t: Option<ast::TypeRef<'a>>, out: &mut Vec<ast::TypeRef<'a>>) {
    let Some(t) = t else { return };
    if t.item().is_some() {
        leaf_types(t.item(), out);
        leaf_types(t.map_value(), out);
    } else {
        out.push(t);
    }
}

/// Each type alias kept, by name: its file, whose names it uses (a dependency's
/// surface names its own types bare [X1]), and the type it names as written.
pub(crate) type AliasTypes<'a> = std::collections::BTreeMap<String, (&'a str, ast::TypeRef<'a>)>;

/// The type alias a written type names, as it is written: none where the name is a
/// type's (an alias never takes one) or the type is another mod's (`beltworks.X`).
pub(crate) fn alias_named<'a>(
    p: &HostPrelude,
    aliases: &AliasTypes<'a>,
    file: &str,
    t: ast::TypeRef<'_>,
) -> Option<(&'a str, ast::TypeRef<'a>)> {
    let named = p.type_written(file, t)?;
    if p.ty(named).is_some() {
        return None;
    }
    aliases.get(named).copied()
}

/// Whether what alias type `t` names, other aliases spelled out, is wrong where the
/// alias is declared: a name that is no type (or a struct never declared), or the
/// alias itself.
fn alias_broken(
    p: &HostPrelude,
    aliases: &AliasTypes<'_>,
    (file, t): (&str, ast::TypeRef<'_>),
    depth: usize,
) -> bool {
    let mut leaves = Vec::new();
    leaf_types(Some(t), &mut leaves);
    leaves.into_iter().any(|t| {
        let Some(named) = p.type_written(file, t) else {
            return false;
        };
        if p.engine_qualified(t)
            || p.ty(named).is_some()
            || p.conserved_kind(named).is_some()
            || p.is_script_type(named)
        {
            return false;
        }
        match aliases.get(named) {
            Some(at) => depth >= aliases.len() || alias_broken(p, aliases, *at, depth + 1),
            None => true,
        }
    })
}

/// The mod's type aliases and its dependencies' `pub` ones [F12, F16] that keep
/// their names, the mod's own first: known before any struct's field is read, so
/// a field may name one. A name already a type's is P0404, as is one declared
/// twice. The mod's own names win over a dependency's, as a type's do, and a
/// dependency's alias whose name is taken is left out without a word.
fn kept_aliases<'a>(
    prelude: &mut HostPrelude,
    all: &[TypeFile<'a>],
    types: &[(&str, &str, TextRange)],
    diags: &mut Vec<(String, Diagnostic)>,
) -> Vec<AliasDecl<'a>> {
    let mut decls: Vec<(&'a str, Option<&'a str>, ast::TypeAlias<'a>)> = Vec::new();
    for f in all {
        let Some(sf) = ast::SourceFile::cast(f.tree) else {
            continue;
        };
        for a in sf.type_aliases() {
            if f.origin.is_none() || a.is_pub() {
                decls.push((f.path, f.origin, a));
            }
        }
    }
    // The mod's own first: its names win.
    decls.sort_by_key(|(_, origin, _)| origin.is_some());
    let mut keep: Vec<AliasDecl<'a>> = Vec::new();
    for (file, origin, a) in decls {
        let Some(n) = a.name() else { continue };
        let held = match origin {
            Some(o) => prelude.type_of_mod(o, &n.text).to_string(),
            None => n.text.clone(),
        };
        let earlier = keep.iter().find(|k| k.held == held);
        let taken = prelude.ty(&held).is_some() || types.iter().any(|(t, _, _)| *t == held);
        if origin.is_some() {
            if !taken && earlier.is_none() {
                keep.push(AliasDecl {
                    file,
                    origin,
                    held,
                    item: a,
                });
            }
            continue;
        }
        if taken {
            diags.push((
                file.to_string(),
                Diagnostic::error(
                    "P0404",
                    n.range,
                    format!(
                        "`{}` is already a type's name, so a type alias can't take it",
                        n.text
                    ),
                )
                .help("give the alias another name"),
            ));
        } else if let Some(AliasDecl {
            file: first_file,
            item: first,
            ..
        }) = earlier
        {
            let d = Diagnostic::error("P0404", n.range, format!("`{}` is declared twice", n.text));
            let at = first.name().map_or(first.syntax().range, |x| x.range);
            diags.push((
                file.to_string(),
                if *first_file == file {
                    d.label(at, "first declared here")
                } else {
                    d.help(format!("the first is in {first_file}"))
                },
            ));
        } else {
            // A `pub` struct's field may name it: it is on the surface [X4].
            if a.is_pub() {
                prelude.publics.insert(n.text.clone());
            }
            keep.push(AliasDecl {
                file,
                origin,
                held,
                item: a,
            });
        }
    }
    keep
}

/// Declare the kept aliases ([`kept_aliases`]), each spelled out as the type it
/// names, an alias it names first. Declared after every other type, so an alias
/// may name any of them, and a struct's field may name an alias (it is spelled out
/// where the field is read). An alias that names itself, through other aliases or
/// through a struct or enum that holds it, names no type (P0201). `stuck` is each
/// struct and enum never declared, by what its fields and values name.
fn declare_aliases(
    prelude: &mut HostPrelude,
    decls: &[AliasDecl<'_>],
    stuck: &[Stuck<'_>],
    diags: &mut Vec<(String, Diagnostic)>,
) {
    let mut done: Vec<Option<bool>> = vec![None; decls.len()];
    let mut visiting = Vec::new();
    for i in 0..decls.len() {
        resolve_alias(prelude, decls, stuck, i, &mut done, &mut visiting, diags);
    }
}

/// The aliases of `decls` that alias type `t` names, directly or through what a
/// struct or enum never declared holds, each once.
fn aliases_named(
    prelude: &HostPrelude,
    decls: &[AliasDecl<'_>],
    stuck: &[Stuck<'_>],
    file: &str,
    t: ast::TypeRef<'_>,
) -> Vec<usize> {
    let named = |file: &str, t: ast::TypeRef<'_>| -> Vec<String> {
        let mut leaves = Vec::new();
        leaf_types(Some(t), &mut leaves);
        (leaves.into_iter())
            .filter_map(|t| prelude.type_written(file, t).map(str::to_string))
            .collect()
    };
    let mut todo = named(file, t);
    let mut through: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    while let Some(n) = todo.pop() {
        if let Some(k) = decls.iter().position(|d| d.held == n) {
            if !out.contains(&k) {
                out.push(k);
            }
        } else if let Some((at, s, holds)) = stuck.iter().find(|(_, s, _)| *s == n)
            && !through.contains(&s.as_str())
        {
            through.push(s);
            for h in holds {
                todo.extend(named(at, *h));
            }
        }
    }
    out
}

/// Declare alias `i` of `decls`, the aliases it names first; whether it names a type.
fn resolve_alias(
    prelude: &mut HostPrelude,
    decls: &[AliasDecl<'_>],
    stuck: &[Stuck<'_>],
    i: usize,
    done: &mut Vec<Option<bool>>,
    visiting: &mut Vec<usize>,
    diags: &mut Vec<(String, Diagnostic)>,
) -> bool {
    if let Some(ok) = done[i] {
        return ok;
    }
    let AliasDecl {
        file,
        origin,
        held,
        item: a,
    } = &decls[i];
    let (Some(name), Some(t)) = (a.name(), a.ty()) else {
        // Its syntax error is said.
        done[i] = Some(false);
        return false;
    };
    // A dependency's own build said its mistakes, unless another toolchain's made it.
    let told = origin.is_none_or(|m| prelude.other_toolchain.contains(m));
    if visiting.contains(&i) {
        if told {
            diags.push((
                file.to_string(),
                Diagnostic::error(
                    "P0201",
                    name.range,
                    format!("`{}` names itself, so it names no type", name.text),
                )
                .help("a type alias names a type that is there without it: `type Critter = Entity with Stats`"),
            ));
        }
        done[i] = Some(false);
        return false;
    }
    // The aliases it names, declared first.
    for k in aliases_named(prelude, decls, stuck, file, t) {
        visiting.push(i);
        let ok = resolve_alias(prelude, decls, stuck, k, done, visiting, diags);
        visiting.pop();
        if !ok {
            done[i] = Some(false);
            return false;
        }
    }
    let mut found = Vec::new();
    // Its names as its own file names them: a dependency's surface its own types
    // bare, though the mod holds one as `mod.Name` [X1].
    let ty = crate::items::written_type_in(
        prelude,
        file,
        &prelude.conserved_names.clone(),
        t,
        &mut found,
    );
    if told {
        diags.extend(found.into_iter().map(|d| (file.to_string(), d)));
    }
    let Some(ty) = ty.filter(|ty| !ty.is_error()) else {
        done[i] = Some(false);
        return false;
    };
    let own_with: Vec<(String, TextRange)> = prelude.with_held(file, t);
    let (base, mut with) = match prelude.alias_written(file, t) {
        Some(inner) => (inner.base.clone(), inner.with.clone()),
        None => (
            prelude
                .type_written(file, t)
                .map(str::to_string)
                .unwrap_or_default(),
            Vec::new(),
        ),
    };
    for (w, _) in &own_with {
        if !with.contains(w) {
            with.push(w.clone());
        }
    }
    let written = t
        .syntax()
        .descendant_tokens()
        .iter()
        .filter(|t| !t.kind.is_trivia() && t.kind != patina_syntax::SyntaxKind::Newline)
        .fold(String::new(), |mut out, t| {
            if !out.is_empty()
                && !matches!(t.text.as_str(), "," | "?" | "." | "]" | ":")
                && !out.ends_with(['[', '.'])
            {
                out.push(' ');
            }
            out.push_str(&t.text);
            out
        });
    prelude.aliases.push(AliasSig {
        name: held.clone(),
        ty,
        base,
        with,
        own_with,
        public: a.is_pub(),
        file: file.to_string(),
        name_range: name.range,
        origin: origin.map(str::to_string),
        written,
    });
    if let Some(o) = origin {
        prelude
            .origins
            .entry(held.clone())
            .or_insert_with(|| o.to_string());
    }
    done[i] = Some(true);
    true
}

/// A kind of data file the mod declares: `pub data Chapter in "quests/"` [Q2].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataKindSig {
    /// The kind's name in the engine's registry, `<mod>:<name>`: the root struct's
    /// name in snake case (`chapter`).
    pub name: String,
    /// The folder under `data/`, without slashes at either end (`quests`).
    pub dir: String,
    /// The engine's registry, `<namespace>:<name>`: the mod's key namespace (its id
    /// unless its `mod.toml` names one; the build sets it).
    pub registry: String,
    /// The struct each file is, by index in [`HostPrelude::structs`].
    pub root: u16,
    pub public: bool,
    pub file: String,
    pub range: TextRange,
    /// The dependency that declares it, by id; none for the mod's own [K5].
    pub origin: Option<String>,
}

/// The mod's data kinds, into `prelude.data_kinds`, and its dependencies' `pub` ones
/// (their surfaces'), into `prelude.dep_data_kinds` [K5]; and the records each `ref`
/// names: a struct of the mod with an `id`.
fn data_kinds<'a>(
    prelude: &mut HostPrelude,
    files: &[(&'a str, &'a patina_syntax::SyntaxNode)],
    origin_of: &dyn Fn(&str) -> Option<&'a str>,
    out: &dyn Fn(&str, &patina_syntax::SyntaxToken) -> bool,
    diags: &mut Vec<(String, Diagnostic)>,
) {
    let surface = prelude.surface.clone();
    // A dependency's kind: its root is the dependency's own struct, as its surface
    // declares it. One whose root isn't in scope (a name two dependencies share,
    // or one the mod's own type took) has no files the build can check; the
    // engine checks them at load. Its registry is the dependency's key namespace.
    for (file, tree) in files {
        let Some(origin) = origin_of(file) else {
            continue;
        };
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        let records = Words(&surface).items(sf, KindClass::Records);
        for d in records.filter(|d| d.is_pub()) {
            let Some(n) = d.name() else { continue };
            let Some(root) = prelude.structs.iter().position(|s| {
                s.name == n.text && prelude.origins.get(&n.text).map(String::as_str) == Some(origin)
            }) else {
                continue;
            };
            let dir = d
                .folder()
                .map(patina_syntax::ast::string_value)
                .unwrap_or_default()
                .trim_matches('/')
                .to_string();
            let name = crate::items::snake(&n.text);
            if dir.is_empty() || prelude.dep_data_kinds.iter().any(|k| k.dir == dir) {
                continue;
            }
            let registry = format!("{}:{name}", prelude.key_ns(origin));
            prelude.dep_data_kinds.push(DataKindSig {
                registry,
                name,
                dir,
                root: root as u16,
                public: true,
                file: file.to_string(),
                range: n.range,
                origin: Some(origin.to_string()),
            });
        }
    }
    let own = |p: &HostPrelude, name: &str| {
        p.structs
            .iter()
            .position(|s| s.name == name && !s.file.is_empty() && !p.is_foreign(name))
    };
    // Each `ref`'s record.
    let mut wrong = Vec::new();
    for s in &prelude.structs {
        for (i, r) in s.refs.iter().enumerate() {
            let Some(target) = r else { continue };
            let at = s.field_ranges.get(i).copied().unwrap_or(s.name_range);
            let msg = match own(prelude, target) {
                None => format!("there is no struct `{target}` in this mod for a `ref` to name"),
                Some(t) if prelude.structs[t].shape().field("id").map(|f| f.1) != Some(Ty::Str) => {
                    format!("`{target}` has no `id: string`: a `ref` names a record by its id")
                }
                Some(_) => continue,
            };
            wrong.push((s.file.clone(), Diagnostic::error("P0201", at, msg)));
        }
    }
    diags.extend(wrong);
    for (file, tree) in files {
        if origin_of(file).is_some() {
            continue;
        }
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for d in Words(&surface).items(sf, KindClass::Records) {
            let Some(n) = d.name() else { continue };
            if out(file, n) {
                continue;
            }
            let Some(root) = own(prelude, &n.text) else {
                diags.push((
                    file.to_string(),
                    Diagnostic::error(
                        "P0201",
                        n.range,
                        format!("there is no struct `{}` in this mod: each file of a kind of data is one", n.text),
                    ),
                ));
                continue;
            };
            let written = d
                .folder()
                .map(patina_syntax::ast::string_value)
                .unwrap_or_default();
            let dir = written.trim_matches('/').to_string();
            let fine = !dir.is_empty()
                && dir.split('/').all(|part| {
                    !part.is_empty()
                        && part != "."
                        && part != ".."
                        && part.bytes().all(|b| {
                            b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
                        })
                });
            if !fine {
                let at = d.folder().map_or(n.range, |t| t.range);
                diags.push((
                    file.to_string(),
                    Diagnostic::error(
                        "P0201",
                        at,
                        format!("`{written}` isn't a folder under `data/`"),
                    )
                    .help("name a folder in lowercase, as `\"quests/\"`"),
                ));
                continue;
            }
            let name = crate::items::snake(&n.text);
            if prelude
                .data_kinds
                .iter()
                .any(|k| k.name == name || k.dir == dir)
            {
                diags.push((
                    file.to_string(),
                    Diagnostic::error(
                        "P0404",
                        n.range,
                        format!(
                            "a kind of data in `{dir}` or of `{}` is declared twice",
                            n.text
                        ),
                    ),
                ));
                continue;
            }
            // A dependency's kind has the folder: its files are the dependency's
            // kind's, wherever they are written (the engine's one owner of a
            // folder) [K5].
            if let Some(theirs) = prelude.dep_data_kinds.iter().find(|k| k.dir == dir) {
                let root = &prelude.structs[theirs.root as usize].name;
                let whose = theirs.origin.clone().unwrap_or_default();
                diags.push((
                    file.to_string(),
                    Diagnostic::error(
                        "P0404",
                        d.folder().map_or(n.range, |t| t.range),
                        format!("`{dir}/` is already a kind of data: `{whose}`'s `{root}`"),
                    )
                    .help(format!(
                        "files in `data/{dir}/` are `{root}`s; give this kind a folder of its own"
                    )),
                ));
                continue;
            }
            let registry = format!("{}:{name}", prelude.module);
            prelude.data_kinds.push(DataKindSig {
                registry,
                name,
                dir,
                root: root as u16,
                public: d.is_pub(),
                file: file.to_string(),
                range: n.range,
                origin: None,
            });
        }
    }
}

/// The type names a written type holds: its own, its item's for a list, its key's
/// and its value's for a map.
fn type_names<'a>(t: Option<ast::TypeRef<'a>>, out: &mut Vec<&'a patina_syntax::SyntaxToken>) {
    let Some(t) = t else { return };
    if let Some(item) = t.item() {
        type_names(Some(item), out);
        type_names(t.map_value(), out);
    } else if t.qualifier().is_none()
        && let Some(n) = t.name()
    {
        out.push(n);
    }
}

/// The range written as type `t`, or as what its lists and maps hold: `1..10` of
/// `[1..10]`. A range is a setting's type only (P0933).
fn range_in(t: Option<ast::TypeRef<'_>>) -> Option<ast::RangeType<'_>> {
    let t = t?;
    t.range_type()
        .or_else(|| range_in(t.item()))
        .or_else(|| range_in(t.map_value()))
}

/// The type names written types name, each list's and map's items' included.
fn names_of<'a>(
    types: impl IntoIterator<Item = Option<ast::TypeRef<'a>>>,
) -> Vec<&'a patina_syntax::SyntaxToken> {
    let mut names = Vec::new();
    for t in types {
        type_names(t, &mut names);
    }
    names
}

/// The words that name a mod or the host before a type, in a written type at any depth
/// (`base` of `[base.Pos]`).
fn qualifiers(n: &patina_syntax::SyntaxNode) -> Vec<&patina_syntax::SyntaxToken> {
    use patina_syntax::SyntaxKind as K;
    let own = (n.kind == K::ModQualifier).then(|| n.token_kind(K::Ident));
    own.flatten()
        .into_iter()
        .chain(n.nodes().flat_map(qualifiers))
        .collect()
}

/// The type a starting value names when it is written by its type: `Mood` of
/// `Mood.glad`, `Secret(n: 1)` and `Shape.circle(r: 1m)`.
fn init_type_name(init: Option<ast::Expr<'_>>) -> Option<&patina_syntax::SyntaxToken> {
    use patina_syntax::ast::ExprKind as E;
    let init = init?;
    let named = match init.kind() {
        E::Call {
            callee: Some(callee),
            ..
        } => callee,
        _ => init,
    };
    match named.kind() {
        E::Name(n) => Some(n),
        E::Field {
            base: Some(base), ..
        } => match base.kind() {
            E::Name(n) => Some(n),
            _ => None,
        },
        _ => None,
    }
}

/// The units a written type's `with` clauses name, a list's and a map's items'
/// included: `Stats` and `Brain` of `[Entity with Stats, Brain]`.
fn type_withs<'a>(t: Option<ast::TypeRef<'a>>, out: &mut Vec<&'a patina_syntax::SyntaxToken>) {
    let Some(t) = t else { return };
    if let Some(item) = t.item() {
        type_withs(Some(item), out);
        type_withs(t.map_value(), out);
    } else {
        out.extend(t.with());
    }
}

/// The names of the structs and enums code in file `file` may write: every file's, the
/// host's, and what the file imports.
fn value_types<'a>(
    prelude: &'a HostPrelude,
    file: &str,
    files: &[(&str, &'a patina_syntax::SyntaxNode)],
) -> std::collections::BTreeSet<&'a str> {
    let declared = files
        .iter()
        .filter_map(|(_, tree)| ast::SourceFile::cast(tree))
        .flat_map(|sf| {
            (sf.enums().filter_map(|e| e.name()))
                .chain(sf.structs().filter_map(|s| s.name()))
                .chain(sf.type_aliases().filter_map(|a| a.name()))
                .map(|n| n.text.as_str())
                .collect::<Vec<_>>()
        });
    declared
        .chain(prelude.enums.iter().map(|e| e.name.as_str()))
        .chain(prelude.structs.iter().map(|s| s.name.as_str()))
        .chain((prelude.imports.iter().filter(|i| i.file == file)).map(|i| i.called.as_str()))
        .collect()
}

/// A default uses only what its trait itself promises [X3]: the function's own
/// parameters, what its code declares, values written out (`.glad`, `Point(x: 1)`) and
/// worked out from them (`max(a, b)`), and the trait's other functions. Anything else
/// belongs to one offerer or another, and the default is every offerer's. `types` are the
/// structs' and enums' names its file may write.
fn default_uses(
    t: ast::TraitItem<'_>,
    f: ast::FnMember<'_>,
    trait_name: &str,
    file: &str,
    types: &std::collections::BTreeSet<&str>,
    diags: &mut Vec<(String, Diagnostic)>,
) {
    use patina_syntax::{SyntaxElement, SyntaxKind as K, SyntaxNode};
    let code: &SyntaxNode = match (f.body(), f.arrow_value()) {
        (Some(b), _) => b.syntax(),
        (None, Some(v)) => v.0,
        (None, None) => return,
    };
    let promised: Vec<String> = t
        .fns()
        .filter_map(|f| f.name().map(|n| n.text.clone()))
        .collect();
    // The names its own code may use: its parameters, and whatever it declares.
    let mut own: Vec<String> = f
        .params()
        .filter_map(|p| p.name().map(|n| n.text.clone()))
        .collect();
    own.extend(
        code.descendants()
            .into_iter()
            .filter(|n| n.kind == K::Name)
            .filter_map(|n| n.token_kind(K::Ident))
            .map(|n| n.text.clone()),
    );
    fn walk(
        node: &SyntaxNode,
        called: bool,
        own: &[String],
        promised: &[String],
        types: &std::collections::BTreeSet<&str>,
        found: &mut Vec<(patina_syntax::TextRange, String)>,
    ) {
        // A case (`.glad`), which its place says the enum of.
        if node.kind == K::DotCase {
            return;
        }
        if node.kind == K::NameRef {
            if let Some(n) = node.token_kind(K::Ident) {
                let fine = matches!(n.text.as_str(), "true" | "false" | "none")
                    || own.contains(&n.text)
                    || (called && promised.contains(&n.text))
                    || (called && crate::items::COMPUTES.contains(&n.text.as_str()))
                    || types.contains(n.text.as_str());
                if !fine {
                    found.push((n.range, n.text.clone()));
                }
            }
            return;
        }
        // A member's name (`x.name`) is whatever its value has: only the value
        // before the dot is a name of the default's own.
        let member = matches!(node.kind, K::FieldExpr | K::OptFieldExpr);
        let mut first = true;
        for c in &node.children {
            if let SyntaxElement::Node(n) = c {
                if member && !first {
                    break;
                }
                // The function a call names is its first part.
                let called = node.kind == K::CallExpr && first;
                walk(n, called, own, promised, types, found);
                first = false;
            }
        }
    }
    // A trait's function can't wait, its default included, offered or not [X3]:
    // whoever calls it through the trait is in the middle of its own run. (A default
    // calls only the trait's functions, which can't wait either.)
    if let Some(w) = code
        .descendants()
        .into_iter()
        .find(|n| n.kind == K::WaitExpr)
    {
        let fname = f.name().map(|n| n.text.clone()).unwrap_or_default();
        let at = w
            .tokens()
            .find(|t| t.text == "wait")
            .map_or(w.range, |t| t.range);
        diags.push((
            file.to_string(),
            Diagnostic::error(
                "P0818",
                at,
                format!("`{fname}` is one of `{trait_name}`'s functions, and a trait's function can't `wait`."),
            )
            .help("Put the waiting part in its own function and `start` it."),
        ));
    }
    let mut found = Vec::new();
    walk(code, false, &own, &promised, types, &mut found);
    for (range, name) in found {
        diags.push((
            file.to_string(),
            Diagnostic::error(
                "P0435",
                range,
                format!(
                    "A default can use only what `{trait_name}` itself promises, and `{name}` isn't one of its functions."
                ),
            )
            .help(format!(
                "A default is every offerer's, so it can't read what one of them has. `{trait_name}` promises: {}.",
                promised.join(", ")
            )),
        ));
    }
}

/// A field's default: a value written out, as a var's starting value is (see
/// [`crate::items::written`]), and of the field's type. A mistake in it is reported
/// here, where it is written, so a struct built without the field never holds a
/// value of another type.
/// What is wrong with `sum` on value `name` of case `case`, if anything: a summed
/// value is a whole number, and a case sums one [rung 13, E4].
fn case_sum_mistake(
    case: &str,
    name: &patina_syntax::SyntaxToken,
    ty: Ty,
    earlier: Option<&patina_syntax::SyntaxToken>,
) -> Option<Diagnostic> {
    if let Some(first) = earlier {
        return Some(
            Diagnostic::error(
                "P0495",
                name.range,
                format!(
                    "`{case}` sums `{}` already: a case sums one value, which equal raises in a tick add up",
                    first.text
                ),
            )
            .help(format!("take `sum` off `{}` or `{}`", first.text, name.text)),
        );
    }
    (ty != Ty::Int).then(|| {
        Diagnostic::error(
            "P0494",
            name.range,
            format!(
                "`{}` is summed, so it is an int: equal raises in a tick add it up",
                name.text
            ),
        )
        .help(format!(
            "write `sum {}: int`, or take `sum` off it",
            name.text
        ))
    })
}

/// A type a host prelude writes: a name it declares (`Player`, `Player?`), a list of
/// one (`[Player]`, its `?` after the `]` the list's own: `[Player]?`) [rung 13], or a
/// map (`[string: float]`) [A5]. A type it can't read is an error at the type, never
/// a parameter that silently takes nothing.
fn prelude_type(p: &HostPrelude, t: ast::TypeRef<'_>, diags: &mut Vec<Diagnostic>) -> Ty {
    let wrap = |ty: Ty| {
        if t.optional() && !ty.is_error() {
            Ty::opt(ty)
        } else {
            ty
        }
    };
    if t.is_map() {
        let (Some(k), Some(v)) = (t.item(), t.map_value()) else {
            diags.push(Diagnostic::error(
                "P0802",
                t.range(),
                "a map type names its key and its value: `[string: float]`",
            ));
            return Ty::Error;
        };
        let (key, value) = (prelude_type(p, k, diags), prelude_type(p, v, diags));
        if key.is_error() || value.is_error() {
            return Ty::Error;
        }
        return wrap(Ty::map(key, value));
    }
    if t.is_list() {
        let Some(item) = t.item() else {
            diags.push(Diagnostic::error(
                "P0802",
                t.range(),
                "a list type names what it holds: `[Door]`",
            ));
            return Ty::Error;
        };
        let item = prelude_type(p, item, diags);
        if item.is_error() {
            return Ty::Error;
        }
        return wrap(Ty::list(item));
    }
    let Some(n) = t.name() else {
        diags.push(Diagnostic::error(
            "P0802",
            t.range(),
            "the prelude can't read this type",
        ));
        return Ty::Error;
    };
    match p.ty(&n.text) {
        Some(ty) => wrap(ty),
        None => {
            diags.push(Diagnostic::error(
                "P0802",
                n.range,
                format!("the prelude names no type `{}`", n.text),
            ));
            Ty::Error
        }
    }
}

fn field_default(
    e: ast::Expr<'_>,
    field: &str,
    ty: Ty,
    p: &HostPrelude,
    file: &str,
    diags: &mut Vec<Diagnostic>,
) -> Option<crate::items::Const> {
    use crate::items::{Written, a_type, fit, written};
    // A list field's default is a list written out, each item a value: `[]` [Q6].
    if let (Ty::List(inner), ast::ExprKind::List(items)) = (ty, e.kind()) {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            out.push(field_default(item, field, *inner, p, file, diags)?);
        }
        return Some(crate::items::Const::List(out));
    }
    match written(e, Some(ty), p, file, diags) {
        Written::Value(c, vty, range) => match fit(c, vty, ty) {
            Some((c, _)) => Some(c),
            None => {
                diags.push(Diagnostic::error(
                    "P0301",
                    range,
                    format!(
                        "`{field}` is {}, but its default is {}",
                        a_type(p, ty),
                        a_type(p, vty)
                    ),
                ));
                None
            }
        },
        Written::Reported => None,
        Written::BareCase(case, range) => {
            diags.push(crate::items::bare_case(p, &case, range));
            None
        }
        Written::Not => {
            diags.push(
                Diagnostic::error(
                    "P0409",
                    e.range(),
                    "a field's default must be a value written out in this compiler",
                )
                .help("write the value itself: a number with its unit, `none` or an enum case"),
            );
            None
        }
    }
}

/// A dependency's surface's `deprecated("…")` items and members, into `out`: a
/// type by its name, a member as `Type.member` (a unit's function, event and
/// `pub var`, a struct's field, a trait's function) [X6; crossmod-1 I].
pub(crate) fn deprecations(
    sf: ast::SourceFile<'_>,
    host: Words<'_>,
    out: &mut std::collections::BTreeMap<String, String>,
) {
    let mut put = |node: &patina_syntax::SyntaxNode, name: Option<&patina_syntax::SyntaxToken>| {
        if let (Some(n), Some(why)) = (name, ast::deprecation(node)) {
            out.insert(n.text.clone(), why);
        }
    };
    for e in sf.enums() {
        put(e.syntax(), e.name());
    }
    for s in sf.structs() {
        put(s.syntax(), s.name());
    }
    for t in sf.traits() {
        put(t.syntax(), t.name());
    }
    for a in host.items(sf, KindClass::Conserved) {
        put(a.syntax(), a.name());
    }
    // A struct's fields and a trait's functions, as `Struct.field` and
    // `Trait.function` [X6].
    for s in sf.structs() {
        let Some(name) = s.name() else { continue };
        for f in s.fields() {
            if let (Some(n), Some(why)) = (f.name(), ast::deprecation(f.syntax())) {
                out.insert(format!("{}.{}", name.text, n.text), why);
            }
        }
    }
    for t in sf.traits() {
        let Some(name) = t.name() else { continue };
        for f in t.fns() {
            if let (Some(n), Some(why)) = (f.name(), ast::deprecation(f.syntax())) {
                out.insert(format!("{}.{}", name.text, n.text), why);
            }
        }
    }
    for c in host.items(sf, KindClass::Attached) {
        let Some(name) = c.name() else { continue };
        if let Some(why) = ast::deprecation(c.syntax()) {
            out.insert(name.text.clone(), why);
        }
        for m in c.members() {
            let member = match m {
                ast::Member::Fn(f) => f.name().map(|n| (f.syntax(), n)),
                ast::Member::Event(e) => e.name().map(|n| (e.syntax(), n)),
                ast::Member::Var(v) => v.name().map(|n| (v.syntax(), n)),
                _ => None,
            };
            if let Some((node, n)) = member
                && let Some(why) = ast::deprecation(node)
            {
                out.insert(format!("{}.{}", name.text, n.text), why);
            }
        }
    }
}
