//! The host's surface profile: the words a host adds to Patina, and what each means.
//!
//! Patina's parser knows no host words. It reads a host's declarations, modifiers,
//! context blocks and trigger words by their shape (`<word> Name {`, `<word> var`,
//! `<word> { … }`, `on <word> name(…)`), so formatting, fuzzing and an editor's
//! syntax features need no host. The checker then asks the host's **surface profile**
//! what each word is: which kind of declaration `component` declares, whether `sync`
//! may stand before a `var`, what `server { }` narrows code to. A word the profile
//! doesn't name is an error where it is written.
//!
//! A host writes its profile as the `surface` section of its `host.json`:
//!
//! ```json
//! "surface": {
//!   "version": 1,
//!   "kinds": {
//!     "actor":  { "class": "attached", "shape": "body" },
//!     "points": { "class": "conserved", "shape": "bare" }
//!   },
//!   "modifiers": {
//!     "saved": { "class": "replicate", "on": ["var"] }
//!   },
//!   "sides": { "host": { "role": "authority" } },
//!   "reserved": ["actor"]
//! }
//! ```
//!
//! Every table is optional; an empty profile is a host with no words of its own, whose
//! scripts are the core language alone. Each entry's `class` names the core semantics
//! the checker gives the word; the word itself is the host's to choose. A Bevy plugin
//! or a headless host can generate the JSON without a Patina parser.
//!
//! The words a profile declares are read with [`SurfaceProfile::parse`] (one section)
//! or as part of a host description ([`crate::HostDescription::parse`]). A profile may
//! declare no word the core owns, and one made of several sources is joined by
//! [`crate::words::merge`].

use std::collections::BTreeMap;

use serde_json::Value as Json;

pub use crate::groups::GroupDecl;
pub use crate::lowering::LoweringSurface;
pub use crate::types::TypeSurface;

/// The version of the profile format this compiler reads.
pub const SURFACE_VERSION: u64 = 1;

/// A host's surface profile: every word a host adds to the language, by table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SurfaceProfile {
    /// Declaration kinds (`component Door { … }`, `amount Coins`), by their word.
    pub kinds: BTreeMap<String, KindDecl>,
    /// Modifiers written before a declaration, a member, a field or a case's value
    /// (`client component`, `sync var`, `predicted on`), by their word.
    pub modifiers: BTreeMap<String, ModifierDecl>,
    /// The sides code runs on (`server`, `client`, `editor`), by their word.
    pub sides: BTreeMap<String, SideDecl>,
    /// Context blocks: a word before a block statement that narrows the code in it
    /// to a side (`server { … }`), by their word.
    pub contexts: BTreeMap<String, ContextDecl>,
    /// Trigger families: a word between `on` and a name (`on request sell(…)`), by
    /// their word.
    pub trigger_families: BTreeMap<String, TriggerFamilyDecl>,
    /// Trigger options: a labelled value after a timer's interval (`on every 20t,
    /// chance: 0.05`), by their word.
    pub trigger_options: BTreeMap<String, TriggerOptionDecl>,
    /// Var clauses: a word and a `.case` after a var's starting value (`merge .mean`),
    /// by their word.
    pub var_clauses: BTreeMap<String, VarClauseDecl>,
    /// Handler forms: an event word a kind's handler hears that is no host event but a
    /// form the core runs itself (`on tick`, a timer of one tick), by their word. A
    /// kind takes the forms its [`KindHears::forms`] lists. The core's own forms,
    /// `on every` and `on start`, are no host's: their words are the core's.
    pub handler_forms: BTreeMap<String, HandlerFormDecl>,
    /// The words of the host's prelude for how values are carried, its built-in
    /// handle types, its literal types and its units.
    pub types: TypeSurface,
    /// Words code can't use as a name or a value, beside the core's own keywords:
    /// `sync` written as a variable's name is "a keyword of this host".
    pub reserved: Vec<String>,
    /// The nouns the core's messages fill in when they speak of a host's things,
    /// by role (`"holder": "component"` makes "a component's var"). A role the
    /// host doesn't fill reads as the core's own neutral noun.
    pub words: BTreeMap<String, String>,
    /// Host forms: the host members whose calls the host's dialect checks itself,
    /// each by its binding's target (`guest:spawn`), or a prefix of targets ending in
    /// `*` (`guest:screen.open*`). The checker hands such a call to the dialect's
    /// `resolve` before it reads the arguments ([`SurfaceProfile::is_host_form`]).
    pub host_forms: Vec<String>,
    /// What lowering does for the host's members beyond a call: members the
    /// compiled code works out itself, members handed the run's carrier or site,
    /// anchors, jobs and setting arguments ([`LoweringSurface`]).
    pub lowering: LoweringSurface,
    /// Surface marks: marks the host's dialect writes before an item's signature
    /// on a mod's published surface (`@predicted`), which a dependent reads back
    /// and a release is graded by, by their words ([`MarkDecl`]).
    pub marks: BTreeMap<String, MarkDecl>,
    /// The events the host fires into a mod, by their names, each with the values
    /// it carries ([`crate::events`]): heard by handlers and waited for by paused
    /// calls, fired through the world's `guest.fire` export.
    pub events: BTreeMap<String, crate::events::HostEventDecl>,
    /// Host members that code writes under another member's name, by the member's
    /// name: a form the host's dialect reads a call as (`"block_as": "block_at"`, a
    /// call `world.block_at(p, as: @kind)` Manifold's dialect checks as the member
    /// `block_as`). An editor never offers such a member by its own name; its hover
    /// and signature help show it as written ([`SurfaceProfile::written_as`]).
    pub written_as: BTreeMap<String, String>,
    /// Group kinds: asset kinds whose entries are groups of players, each keyed like
    /// the unit that names its kind (Manifold's `team_kind`), by the asset kind
    /// ([`crate::groups`]). `sync(<component>)` names one as a var's audience.
    pub groups: BTreeMap<String, GroupDecl>,
    /// Scope words: a word before an event's name in a handler (`on realm.happened`,
    /// Manifold's `realm`) that hears the event of that name one of the mod's
    /// attached units declares and raises on the scope's carrier. The checker finds
    /// which unit's it is once every unit is known.
    pub scopes: Vec<String>,
    /// The roles the prelude's globals play, each role's key with the global's name
    /// (`"globals": { "world": "world", "data": "data" }`; [`crate::roles::GlobalRole`]).
    pub globals: BTreeMap<String, String>,
    /// A host part's event code may wait for, with the host event that wakes the
    /// wait (`"part_waits": { "PathFollower.arrived": "Entity.path_done" }`). Every
    /// other event of a part is heard by a handler, not waited for (P0820).
    pub part_waits: BTreeMap<String, String>,
    /// Which of the prelude's events plays each role the core's rules name, by the
    /// role's key (`"event_roles": { "settings_changed": "settings_changed" }`;
    /// [`crate::roles::EventRole`]).
    pub event_roles: BTreeMap<String, String>,
    /// Which of the host's asset kinds plays each role the core's rules name, by the
    /// role's key (`"asset_roles": { "narrowed_carries": "player_component" }`;
    /// [`crate::roles::AssetRole`]).
    pub asset_roles: BTreeMap<String, String>,
    /// Which of the host's words for a saved field's kind plays each role the
    /// reload check's conversions name, by the role's key (`"saved_kinds": {
    /// "handle": "EntityRef", "asset": "AssetRef" }`; [`crate::roles::SavedKindRole`]).
    pub saved_kinds: BTreeMap<String, String>,
}

/// One surface mark: a comment (`// <word>`) the host's dialect puts after an
/// item's signature on its mod's published surface. The core writes it where the
/// dialect says ([`MarkOn`]), reads it back for a dependent, and grades a release
/// that loses it by [`MarkDecl::breaking`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkDecl {
    /// What carries it.
    pub on: MarkOn,
    /// Whether a release that loses it breaks a dependent built against it. One
    /// gained never does.
    pub breaking: bool,
}

/// What a surface mark is written on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkOn {
    /// A `pub fn`'s line.
    Fn,
}

impl MarkOn {
    fn parse(s: &str) -> Option<MarkOn> {
        (s == "fn").then_some(MarkOn::Fn)
    }
}

/// One declaration kind: the word that opens it, the shape it is written in, and the
/// core semantics it gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindDecl {
    /// What the checker does with a declaration of the kind.
    pub class: KindClass,
    /// How a declaration of the kind is written.
    pub shape: KindShape,
    /// The side its code runs on (a key of [`SurfaceProfile::sides`]); `None` for the
    /// authority's (`"side": "editor"` for Manifold's brushes).
    pub side: Option<String>,
    /// Which events its handlers hear.
    pub hears: KindHears,
    /// The names its code reads without declaring them, each with what it is
    /// (`"entity": "carrier"`: the entity a unit is on). A receiver one kind
    /// declares is no name in another kind's code ([`Receiver`]).
    pub receivers: BTreeMap<String, Receiver>,
}

/// What a kind's receiver is: a name its code reads without declaring it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Receiver {
    /// The entity the unit is on: its holder. Code of a unit that is on no entity
    /// (a struct's, a tool's) has none to read.
    Carrier,
    /// The host's global of the name (the block Manifold's block code runs for):
    /// only code of a kind that declares it reads it.
    Global,
}

impl Receiver {
    fn parse(s: &str) -> Option<Receiver> {
        Some(match s {
            "carrier" => Receiver::Carrier,
            "global" => Receiver::Global,
            _ => return None,
        })
    }
}

/// Which events a kind's handlers hear (`"hears": { … }` of a kind). Every field is
/// optional: a kind that says nothing hears the host's events that no kind's
/// [`KindHears::prefix`] claims, its own events, and the core's `on every`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KindHears {
    /// The one event it hears, and nothing else (Manifold's brush hears only
    /// `stroke`). No other kind hears it.
    pub only: Option<String>,
    /// The host events it hears are those named under this prefix, by their short
    /// names (`"Block."`: a block's `on use` hears the host's `Block.use`). A kind
    /// without the prefix never hears them.
    pub prefix: Option<String>,
    /// Host events it also hears by their full names, beside its prefix's (an item's
    /// `press`).
    pub also: Vec<String>,
    /// The host's handler forms it takes ([`SurfaceProfile::handler_forms`]:
    /// Manifold's `tick`).
    pub forms: Vec<String>,
}

/// A handler form: `on <word>` with no host event of that name, which the core runs
/// itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandlerFormDecl {
    /// What the core runs it as.
    pub class: HandlerFormClass,
}

/// The core semantics of a handler form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HandlerFormClass {
    /// A timer whose interval is one tick: the handler runs on every tick its holder
    /// is in the world (`on tick`).
    EveryTick,
}

impl HandlerFormClass {
    fn parse(s: &str) -> Option<HandlerFormClass> {
        Some(match s {
            "every_tick" => HandlerFormClass::EveryTick,
            _ => return None,
        })
    }
}

/// The core semantics of a declaration kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum KindClass {
    /// State and behaviour attached to an entity, one copy for each entity that
    /// carries it: vars, settings, events, handlers and functions (`component`).
    Attached,
    /// Behaviour for one host handle at a time (one placed thing of a type), which its
    /// code names by the kind's receiver; no state of its own (`block`).
    PerHandle,
    /// [`KindClass::PerHandle`] with vars kept for each handle (`item`, whose vars
    /// are per stack).
    PerHandleWithState,
    /// Code a tool runs: no entity, no state, its settings the tool's options
    /// (`brush`).
    Tool,
    /// Code attached to another kind's declarations, named for it (`gizmo for Hinge`).
    AttachmentFor,
    /// A conserved quantity type, held as unique values (`amount Coins`).
    Conserved,
    /// A folder of data records of a struct (`data Chapter in "quests/"`).
    Records,
}

impl KindClass {
    fn parse(s: &str) -> Option<KindClass> {
        Some(match s {
            "attached" => KindClass::Attached,
            "per_handle" => KindClass::PerHandle,
            "per_handle_with_state" => KindClass::PerHandleWithState,
            "tool" => KindClass::Tool,
            "attachment_for" => KindClass::AttachmentFor,
            "conserved" => KindClass::Conserved,
            "records" => KindClass::Records,
            _ => return None,
        })
    }
}

/// How a declaration of a kind is written, after its modifiers and its word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KindShape {
    /// `W Name: Traits { members }`.
    Body,
    /// `W for Type { members }`: declarations for another kind's.
    For,
    /// `W Name in "folder/"`.
    InFolder,
    /// `W Name`, alone on its line.
    Bare,
}

impl KindShape {
    fn parse(s: &str) -> Option<KindShape> {
        Some(match s {
            "body" => KindShape::Body,
            "for" => KindShape::For,
            "in_folder" => KindShape::InFolder,
            "bare" => KindShape::Bare,
            _ => return None,
        })
    }
}

/// One modifier: where it may be written, its argument, and the core semantics it
/// gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModifierDecl {
    /// What the checker does with it.
    pub class: ModifierClass,
    /// Where it may be written. A kind's own rules may still refuse it there.
    pub on: Vec<ModifierTarget>,
    /// For a [`ModifierClass::Side`] modifier, the side it puts its declaration on
    /// (a key of [`SurfaceProfile::sides`]).
    pub side: Option<String>,
    /// What may stand in brackets after it (`sync(owner)`); `None` when nothing may.
    pub arg: Option<ModifierArg>,
    /// For a modifier on a handler, the events it may stand on (Manifold's
    /// `predicted` on `press`, `release` and the end of a motion); empty for any.
    pub events: Vec<String>,
}

/// The core semantics of a modifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModifierClass {
    /// The declaration runs on another side than the default one ([`ModifierDecl::side`]):
    /// `client component`.
    Side,
    /// A handler that also runs ahead on the machine whose input raised it, and is
    /// undone where the authority disagrees: `predicted on press(…)`.
    Rollback,
    /// A var's value, or an event's raises, reach the players' machines too; the
    /// argument says which players: `sync var`, `sync(owner) var`.
    Replicate,
    /// A struct whose values are never copied, only handed over: `unique struct`.
    Affine,
    /// A case's value that equal raises within a tick add up: `sum amount: int`.
    TickSum,
    /// A field listing records of which one is enough, which a circle of records may
    /// pass through: `any requires_any: [ref Quest]`.
    RefWayOut,
    /// A var whose value the host keeps outside the running instance, so a new
    /// instance of the mod starts from the value the last one left: the toy host's
    /// `saved var best = 0`. How it is kept is the backend's: the generic backend
    /// loads and saves it through the members `host.json`'s `guest.persist` names.
    Persist,
}

impl ModifierClass {
    fn parse(s: &str) -> Option<ModifierClass> {
        Some(match s {
            "side" => ModifierClass::Side,
            "rollback" => ModifierClass::Rollback,
            "replicate" => ModifierClass::Replicate,
            "affine" => ModifierClass::Affine,
            "tick_sum" => ModifierClass::TickSum,
            "ref_way_out" => ModifierClass::RefWayOut,
            "persist" => ModifierClass::Persist,
            _ => return None,
        })
    }
}

/// Where a modifier may be written.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ModifierTarget {
    /// Before a declaration of the kind of this word (`"kind:component"`), or of any
    /// kind when `None` (`"kind"`).
    Kind(Option<String>),
    /// Before `struct`.
    Struct,
    /// Before `var`.
    Var,
    /// Before `event`.
    Event,
    /// Before `on`.
    Handler,
    /// Before a value of an enum's case (`sum amount: int`).
    CaseField,
    /// Before a struct's field (`any requires_any: [ref Quest]`).
    Field,
}

impl ModifierTarget {
    fn parse(s: &str) -> Option<ModifierTarget> {
        Some(match s {
            "kind" => ModifierTarget::Kind(None),
            "struct" => ModifierTarget::Struct,
            "var" => ModifierTarget::Var,
            "event" => ModifierTarget::Event,
            "handler" => ModifierTarget::Handler,
            "case_field" => ModifierTarget::CaseField,
            "field" => ModifierTarget::Field,
            _ => ModifierTarget::Kind(Some(s.strip_prefix("kind:")?.to_string())),
        })
    }
}

/// What a modifier takes in brackets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModifierArg {
    /// Whether the modifier may be written without it.
    pub optional: bool,
    /// The words it may be, each with the meaning the checker gives it
    /// (`"owner": "owner"`: only the player who owns the entity).
    pub words: BTreeMap<String, String>,
    /// Whether the name of one of the mod's declarations may stand there too
    /// (`sync(Party)`: a unit that names a group kind, [`SurfaceProfile::groups`]).
    pub names: bool,
}

/// A side code runs on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideDecl {
    /// What the side is to the core.
    pub role: SideRole,
    /// The effects code on this side can't make, by the effect's name
    /// ([`EFFECTS`]), each with what the checker says where one is written. Code is
    /// on its unit's side, or in a context block on the block's. The checker asks
    /// this table before the host's own rules (its dialect), so a host whose sides
    /// differ only in what they may do needs no code:
    ///
    /// ```json
    /// "sides": {
    ///   "host":    { "role": "authority" },
    ///   "preview": { "role": "local", "refuses": {
    ///     "wait": { "code": "T0001", "message": "preview code runs at once: it can't wait" }
    ///   } }
    /// }
    /// ```
    pub refuses: BTreeMap<String, Refusal>,
}

/// The effects a side's table may refuse ([`SideDecl::refuses`]), by name: a wait, an
/// assignment, an `emit`, a `start`, a host call, a call on another carrier, adding a
/// unit, opening a context block, leaving one by `break` or `continue`, and a
/// function that gives back no value where it must.
pub const EFFECTS: &[&str] = &[
    "wait",
    "assign",
    "emit",
    "start",
    "host_call",
    "remote_call",
    "add_unit",
    "context",
    "leave_context",
    "no_value",
];

/// What the checker says where a side refuses an effect ([`SideDecl::refuses`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The error's code: the host's own.
    pub code: String,
    /// The error's message.
    pub message: String,
    /// A line of help after it, if any.
    pub help: Option<String>,
}

/// What a side is to the core.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SideRole {
    /// Where the world is decided: code runs here unless something says otherwise.
    Authority,
    /// Each player's own machine, which only changes how things look.
    Local,
    /// The editor, for players with its permission.
    Editor,
}

impl SideRole {
    fn parse(s: &str) -> Option<SideRole> {
        Some(match s {
            "authority" => SideRole::Authority,
            "local" => SideRole::Local,
            "editor" => SideRole::Editor,
            _ => return None,
        })
    }
}

/// A context block: `<word> { … }` as a statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextDecl {
    /// The side the code in it runs on (a key of [`SurfaceProfile::sides`]).
    pub side: String,
    /// The class of the modifier whose code it may stand in (`server { }` only in a
    /// [`ModifierClass::Rollback`] handler), or `None` for anywhere.
    pub within: Option<ModifierClass>,
    /// The backend's entries lowering calls around the block, when the host decides
    /// at run time whether it runs ([`ContextEntries`]); `None` for a block that
    /// always runs where its code does.
    pub entries: Option<ContextEntries>,
}

/// The backend's functions around a context block (`"begin"` and `"end"` in its
/// entry): lowering calls `begin() -> i32` where the block starts, runs the block
/// only when it gives nonzero (Manifold's predicted code runs `server { }` on the
/// server and skips it on the presser's machine), and calls `end()` where the block
/// is left, by its end or by a `return` from inside it. The backend provides both
/// under these names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ContextEntries {
    pub begin: String,
    pub end: String,
}

/// A trigger family: `on <word> name(params) { … }`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TriggerFamilyDecl {
    /// What the checker does with it.
    pub class: TriggerClass,
}

/// The core semantics of a trigger family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TriggerClass {
    /// A named call another side makes, which the handler answers on the authority:
    /// `on request sell(…)`.
    Call,
}

/// A trigger option: `, <word>: value` after a timer's interval.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TriggerOptionDecl {
    /// What the checker does with it.
    pub class: TriggerOptionClass,
}

/// The core semantics of a trigger option.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TriggerOptionClass {
    /// A roll each time the timer fires: the handler runs with this chance.
    Chance,
}

/// A var clause: `<word> .case` after a var's starting value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VarClauseDecl {
    /// What the checker does with it.
    pub class: VarClauseClass,
}

/// The core semantics of a var clause.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VarClauseClass {
    /// How a var's value is merged when two holders of it merge (two item stacks).
    Merge,
}

impl SurfaceProfile {
    /// Whether the profile declares nothing: a host with no words of its own.
    pub fn is_empty(&self) -> bool {
        *self == SurfaceProfile::default()
    }

    /// Read a profile from the `surface` section's JSON text.
    pub fn parse(text: &str) -> Result<SurfaceProfile, String> {
        let j: Json = serde_json::from_str(text).map_err(|e| format!("surface: {e}"))?;
        SurfaceProfile::from_json(&j)
    }

    /// Read a profile from the `surface` section's value (`null` is the empty profile).
    pub fn from_json(j: &Json) -> Result<SurfaceProfile, String> {
        if j.is_null() {
            return Ok(SurfaceProfile::default());
        }
        let root = j;
        let j = j.as_object().ok_or("surface: not an object")?;
        let version = j
            .get("version")
            .and_then(Json::as_u64)
            .unwrap_or(SURFACE_VERSION);
        if version != SURFACE_VERSION {
            return Err(format!(
                "surface: version {version}, and this compiler reads version {SURFACE_VERSION}"
            ));
        }
        let mut p = SurfaceProfile::default();
        for (word, k) in entries(j, "kinds")? {
            let hears = match k.get("hears") {
                None | Some(Json::Null) => KindHears::default(),
                Some(h) => KindHears {
                    only: h.get("only").and_then(Json::as_str).map(str::to_string),
                    prefix: h.get("prefix").and_then(Json::as_str).map(str::to_string),
                    also: strings(h, "also", &word)?,
                    forms: strings(h, "forms", &word)?,
                },
            };
            p.kinds.insert(
                word.clone(),
                KindDecl {
                    class: tag(k, "class", &word, KindClass::parse)?,
                    shape: tag(k, "shape", &word, KindShape::parse)?,
                    side: k.get("side").and_then(Json::as_str).map(str::to_string),
                    hears,
                    receivers: string_map(k, "receivers", &word)?
                        .into_iter()
                        .map(|(name, what)| {
                            Receiver::parse(&what)
                                .map(|r| (name.clone(), r))
                                .ok_or_else(|| {
                                    format!(
                                        "surface: `{word}`'s receiver `{name}` is `{what}`, not `carrier` or `global`"
                                    )
                                })
                        })
                        .collect::<Result<_, String>>()?,
                },
            );
        }
        for (word, m) in entries(j, "modifiers")? {
            let on = strings(m, "on", &word)?
                .iter()
                .map(|s| {
                    ModifierTarget::parse(s)
                        .ok_or_else(|| format!("surface: `{word}`: `on` has `{s}`"))
                })
                .collect::<Result<_, _>>()?;
            let arg = match m.get("arg") {
                None | Some(Json::Null) => None,
                Some(a) => Some(ModifierArg {
                    optional: a.get("optional").and_then(Json::as_bool).unwrap_or(false),
                    words: string_map(a, "words", &word)?,
                    names: a.get("names").and_then(Json::as_bool).unwrap_or(false),
                }),
            };
            p.modifiers.insert(
                word.clone(),
                ModifierDecl {
                    class: tag(m, "class", &word, ModifierClass::parse)?,
                    on,
                    side: m.get("side").and_then(Json::as_str).map(str::to_string),
                    arg,
                    events: strings(m, "events", &word)?,
                },
            );
        }
        for (word, s) in entries(j, "sides")? {
            p.sides.insert(
                word.clone(),
                SideDecl {
                    role: tag(s, "role", &word, SideRole::parse)?,
                    refuses: refusals(s, &word)?,
                },
            );
        }
        for (word, c) in entries(j, "contexts")? {
            let within = match c.get("within").and_then(Json::as_str) {
                Some(w) => Some(
                    ModifierClass::parse(w)
                        .ok_or_else(|| format!("surface: `{word}`: `within` is `{w}`"))?,
                ),
                None => None,
            };
            let entry = |key: &str| c.get(key).and_then(Json::as_str).map(str::to_string);
            let entries = match (entry("begin"), entry("end")) {
                (Some(begin), Some(end)) => Some(ContextEntries { begin, end }),
                (None, None) => None,
                _ => {
                    return Err(format!(
                        "surface: context `{word}` names both a `begin` and an `end`, or neither"
                    ));
                }
            };
            p.contexts.insert(
                word.clone(),
                ContextDecl {
                    side: c
                        .get("side")
                        .and_then(Json::as_str)
                        .ok_or_else(|| format!("surface: `{word}` names no `side`"))?
                        .to_string(),
                    within,
                    entries,
                },
            );
        }
        for (word, t) in entries(j, "trigger_families")? {
            let class = tag(t, "class", &word, |s| {
                (s == "call").then_some(TriggerClass::Call)
            })?;
            p.trigger_families
                .insert(word.clone(), TriggerFamilyDecl { class });
        }
        for (word, t) in entries(j, "trigger_options")? {
            let class = tag(t, "class", &word, |s| {
                (s == "chance").then_some(TriggerOptionClass::Chance)
            })?;
            p.trigger_options
                .insert(word.clone(), TriggerOptionDecl { class });
        }
        for (word, f) in entries(j, "handler_forms")? {
            let class = tag(f, "class", &word, HandlerFormClass::parse)?;
            p.handler_forms
                .insert(word.clone(), HandlerFormDecl { class });
        }
        for (word, v) in entries(j, "var_clauses")? {
            let class = tag(v, "class", &word, |s| {
                (s == "merge").then_some(VarClauseClass::Merge)
            })?;
            p.var_clauses.insert(word.clone(), VarClauseDecl { class });
        }
        if let Some(t) = j.get("types") {
            p.types = TypeSurface::from_json(t)?;
        }
        p.reserved = strings(root, "reserved", "surface")?;
        p.words = string_map(root, "words", "surface")?;
        p.host_forms = strings(root, "host_forms", "surface")?;
        p.written_as = string_map(root, "written_as", "surface")?;
        p.groups = crate::groups::from_json(j.get("groups"))?;
        p.scopes = strings(root, "scopes", "surface")?;
        p.globals = crate::roles::read(j.get("globals"), &crate::roles::global_keys(), "globals")?;
        p.part_waits = string_map(root, "part_waits", "surface")?;
        p.event_roles = crate::roles::read(
            j.get("event_roles"),
            &crate::roles::event_keys(),
            "event_roles",
        )?;
        p.asset_roles = crate::roles::read(
            j.get("asset_roles"),
            &crate::roles::asset_keys(),
            "asset_roles",
        )?;
        p.saved_kinds = crate::roles::read(
            j.get("saved_kinds"),
            &crate::roles::saved_kind_keys(),
            "saved_kinds",
        )?;
        if let Some(l) = j.get("lowering").filter(|l| !l.is_null()) {
            p.lowering = LoweringSurface::from_json(l)?;
        }
        for (word, m) in entries(j, "marks")? {
            // Written `@word` before a declaration: a name, so the lexer reads it.
            let mut chars = word.chars();
            if !chars
                .next()
                .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
                || !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            {
                return Err(format!(
                    "surface: mark `{word}` is not a lowercase name (`@{word}` is how an interface writes it)"
                ));
            }
            let on = tag(m, "on", &word, MarkOn::parse)?;
            let breaking = match m.get("breaking") {
                None | Some(Json::Null) => true,
                Some(Json::Bool(b)) => *b,
                Some(_) => {
                    return Err(format!(
                        "surface: mark `{word}`: `breaking` is not true or false"
                    ));
                }
            };
            p.marks.insert(word.clone(), MarkDecl { on, breaking });
        }
        for (word, e) in entries(j, "events")? {
            p.events
                .insert(word.clone(), crate::events::parse(&word, e)?);
        }
        p.validate()?;
        Ok(p)
    }

    /// The names every table refers to exist: a modifier's or a context's side; no
    /// word is declared twice across the tables a parser could confuse; and no word is
    /// one the core owns ([`crate::words`]).
    pub(crate) fn validate(&self) -> Result<(), String> {
        crate::words::declared_core_words(self)?;
        self.types.validate()?;
        for (word, m) in &self.modifiers {
            if let Some(side) = &m.side
                && !self.sides.contains_key(side)
            {
                return Err(format!("surface: modifier `{word}` names no side `{side}`"));
            }
            if m.class == ModifierClass::Side && m.side.is_none() {
                return Err(format!("surface: modifier `{word}` puts code on no `side`"));
            }
            if self.kinds.contains_key(word) {
                return Err(format!("surface: `{word}` is both a kind and a modifier"));
            }
            for target in &m.on {
                if let ModifierTarget::Kind(Some(kind)) = target
                    && !self.kinds.contains_key(kind)
                {
                    return Err(format!(
                        "surface: modifier `{word}` goes on a kind `{kind}` the host doesn't declare"
                    ));
                }
            }
        }
        for (word, k) in &self.kinds {
            if let Some(side) = &k.side
                && !self.sides.contains_key(side)
            {
                return Err(format!("surface: kind `{word}` names no side `{side}`"));
            }
            if let Some(form) = k
                .hears
                .forms
                .iter()
                .find(|f| !self.handler_forms.contains_key(*f))
            {
                return Err(format!(
                    "surface: kind `{word}` takes a handler form `{form}` the host doesn't declare"
                ));
            }
        }
        for (word, c) in &self.contexts {
            if !self.sides.contains_key(&c.side) {
                return Err(format!(
                    "surface: context `{word}` names no side `{}`",
                    c.side
                ));
            }
        }
        Ok(())
    }

    /// The name of the prelude's global that plays `role`, if one does.
    pub fn global_for(&self, role: crate::roles::GlobalRole) -> Option<&str> {
        self.globals.get(role.key()).map(String::as_str)
    }

    /// The name of the prelude's event that plays `role`, if one does.
    pub fn event_for(&self, role: crate::roles::EventRole) -> Option<&str> {
        self.event_roles.get(role.key()).map(String::as_str)
    }

    /// The asset kind that plays `role`, if one does.
    pub fn asset_kind_for(&self, role: crate::roles::AssetRole) -> Option<&str> {
        self.asset_roles.get(role.key()).map(String::as_str)
    }

    /// The host's word for a saved field's kind that plays `role`, if one does.
    pub fn saved_kind_for(&self, role: crate::roles::SavedKindRole) -> Option<&str> {
        self.saved_kinds.get(role.key()).map(String::as_str)
    }

    /// The kind `word` declares, if the host has it.
    pub fn kind(&self, word: &str) -> Option<&KindDecl> {
        self.kinds.get(word)
    }

    /// The handler form `word` is, if the host has it.
    pub fn handler_form(&self, word: &str) -> Option<&HandlerFormDecl> {
        self.handler_forms.get(word)
    }

    /// The name code writes host member `member` under, when it is a form of another
    /// member ([`SurfaceProfile::written_as`]).
    pub fn written_as(&self, member: &str) -> Option<&str> {
        self.written_as.get(member).map(String::as_str)
    }

    /// Whether the asset kind `kind` is a group kind ([`SurfaceProfile::groups`]).
    pub fn group(&self, kind: &str) -> Option<&GroupDecl> {
        self.groups.get(kind)
    }

    /// What messages call a group of a kind the profile declares: its first group
    /// kind's word, or the core's neutral `group` when it declares none.
    pub fn group_word(&self) -> &str {
        self.groups
            .values()
            .next()
            .map_or("group", |g| g.word.as_str())
    }

    /// Whether some kind hears the host's events under a prefix that `event` is named
    /// with (`Block.use`): a kind without that prefix never hears it.
    pub fn claimed_by_a_prefix(&self, event: &str) -> bool {
        self.kinds
            .values()
            .filter_map(|k| k.hears.prefix.as_deref())
            .any(|p| event.starts_with(p))
    }

    /// What `name` is to code of kind `kind` (by its word): one of its receivers.
    pub fn receiver(&self, kind: &str, name: &str) -> Option<Receiver> {
        self.kinds.get(kind)?.receivers.get(name).copied()
    }

    /// Whether some kind declares a receiver `name` of class `what`.
    pub fn is_receiver(&self, name: &str, what: Receiver) -> bool {
        self.kinds
            .values()
            .any(|k| k.receivers.get(name) == Some(&what))
    }

    /// The words of the kinds of `class`, in word order.
    pub fn kind_words(&self, class: KindClass) -> impl Iterator<Item = &str> {
        self.kinds
            .iter()
            .filter(move |(_, k)| k.class == class)
            .map(|(w, _)| w.as_str())
    }

    /// The modifier `word` is, if the host has it.
    pub fn modifier(&self, word: &str) -> Option<&ModifierDecl> {
        self.modifiers.get(word)
    }

    /// The side `word` is, if the host has it.
    pub fn side(&self, word: &str) -> Option<&SideDecl> {
        self.sides.get(word)
    }

    /// Whether code can't use `word` as a name: a keyword of this host.
    pub fn is_reserved(&self, word: &str) -> bool {
        self.reserved.iter().any(|w| w == word)
    }

    /// Whether a host member bound to `target` is a host form
    /// ([`SurfaceProfile::host_forms`]): a target listed, or one under a listed
    /// prefix.
    pub fn is_host_form(&self, target: &str) -> bool {
        self.host_forms.iter().any(|f| match f.strip_suffix('*') {
            Some(prefix) => target.starts_with(prefix),
            None => f == target,
        })
    }

    /// The host's noun for `role`, or `default` when it has none.
    pub fn word<'a>(&'a self, role: &str, default: &'a str) -> &'a str {
        self.words.get(role).map_or(default, String::as_str)
    }
}

/// The entries of the table `key` of `j`, each a word and its object.
fn entries<'j>(
    j: &'j serde_json::Map<String, Json>,
    key: &str,
) -> Result<Vec<(String, &'j Json)>, String> {
    match j.get(key) {
        None | Some(Json::Null) => Ok(Vec::new()),
        Some(Json::Object(m)) => Ok(m.iter().map(|(w, v)| (w.clone(), v)).collect()),
        Some(_) => Err(format!("surface: `{key}` is not an object of words")),
    }
}

/// Side `word`'s table of refusals ([`SideDecl::refuses`]; none: empty).
fn refusals(j: &Json, word: &str) -> Result<BTreeMap<String, Refusal>, String> {
    let mut out = BTreeMap::new();
    let table = match j.get("refuses") {
        None | Some(Json::Null) => return Ok(out),
        Some(Json::Object(m)) => m,
        Some(_) => return Err(format!("surface: `{word}`: `refuses` is not an object")),
    };
    for (effect, r) in table {
        if !EFFECTS.contains(&effect.as_str()) {
            return Err(format!(
                "surface: `{word}` refuses `{effect}`, which is no effect this compiler knows ({})",
                EFFECTS.join(", ")
            ));
        }
        let field = |key: &str| r.get(key).and_then(Json::as_str).map(str::to_string);
        let (Some(code), Some(message)) = (field("code"), field("message")) else {
            return Err(format!(
                "surface: `{word}`'s refusal of `{effect}` needs a `code` and a `message`"
            ));
        };
        out.insert(
            effect.clone(),
            Refusal {
                code,
                message,
                help: field("help"),
            },
        );
    }
    Ok(out)
}

/// The tag `key` of entry `word`, read by `parse`.
fn tag<T>(j: &Json, key: &str, word: &str, parse: impl Fn(&str) -> Option<T>) -> Result<T, String> {
    let s = j
        .get(key)
        .and_then(Json::as_str)
        .ok_or_else(|| format!("surface: `{word}` has no `{key}`"))?;
    parse(s).ok_or_else(|| {
        format!("surface: `{word}`: `{key}` is `{s}`, which this compiler doesn't know")
    })
}

/// The list of strings `key` of `j` (none: empty).
fn strings(j: &Json, key: &str, owner: &str) -> Result<Vec<String>, String> {
    match j.get(key) {
        None | Some(Json::Null) => Ok(Vec::new()),
        Some(Json::Array(a)) => a
            .iter()
            .map(|x| {
                x.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("surface: `{owner}`: `{key}` holds a non-string"))
            })
            .collect(),
        Some(_) => Err(format!("surface: `{owner}`: `{key}` is not a list")),
    }
}

/// The object of strings `key` of `j` (none: empty).
fn string_map(j: &Json, key: &str, owner: &str) -> Result<BTreeMap<String, String>, String> {
    match j.get(key) {
        None | Some(Json::Null) => Ok(BTreeMap::new()),
        Some(Json::Object(m)) => m
            .iter()
            .map(|(k, v)| {
                v.as_str()
                    .map(|v| (k.clone(), v.to_string()))
                    .ok_or_else(|| format!("surface: `{owner}`: `{key}.{k}` is not a string"))
            })
            .collect(),
        Some(_) => Err(format!("surface: `{owner}`: `{key}` is not an object")),
    }
}

#[cfg(test)]
#[path = "../tests/src/surface_test.rs"]
mod tests;
