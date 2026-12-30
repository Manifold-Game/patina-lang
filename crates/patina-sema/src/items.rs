//! Item trees and signatures: what each file declares, without bodies. An edit inside
//! a body leaves its file's [`shape`](FileItems::shape) unchanged, so nothing that
//! depends only on signatures is recomputed (docs/compiler-architecture.md, "The
//! database").

use std::collections::BTreeMap;

use patina_host::types::Lasting;
use patina_host::{BindingId, FNV_OFFSET, fnv1a};
use patina_syntax::ast::{self, ExprKind, Member};
use patina_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, TextRange};

use crate::diag::Diagnostic;
use crate::dialect::{HandlerForm, HandlerHead, ItemApi, ItemStep};
use crate::kinds::{KindId, UnitExt};
use crate::prelude::HostPrelude;
use crate::runs::kind_runs;
use crate::surface::{
    HandlerFormClass, KindClass, ModifierClass, SideRole, TriggerOptionClass, Words,
};
use crate::ty::Ty;

/// Who a var's value is sent to [C4].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Audience {
    /// A plain `var`: the server only.
    Authority,
    /// `sync`: everyone who can see the entity.
    Public,
    /// `sync(owner)`: the owning player.
    Owner,
    /// `sync(viewers)`: the players with a screen open on the entity (or the block's
    /// cell) [C4; the engine's `Audience::Viewers`].
    Viewers,
    /// `sync(Party)`: the owner and the players who share a group of that kind with
    /// the owner's player; on a group's own entity, its members [M6]. The kind is a
    /// unit whose key the data declares as an entry of a group kind the profile
    /// names ([`patina_host::surface::SurfaceProfile::groups`]); it goes by its key's
    /// type id (FNV-1a of `base:party`).
    Group(u64),
}

impl Audience {
    /// The audience of `sync(Party)` for the group kind keyed `key` [M6].
    pub fn group(key: &str) -> Audience {
        Audience::Group(patina_host::fnv1a(key.as_bytes(), patina_host::FNV_OFFSET))
    }

    /// Whether every machine that sees the entity has the var (`sync`), or its
    /// owner's (`sync(owner)`): what client code may read [P6].
    pub fn local_readable(self) -> bool {
        matches!(self, Audience::Public | Audience::Owner)
    }
}

/// A constant: a starting value or a setting's default.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Const {
    Int(i64),
    Bool(bool),
    Str(String),
    /// A float or a quantity in its canonical unit (radians, seconds), as its bits.
    Float(u64),
    /// An asset by key, without its `@`: `base:brass_key`.
    Asset(String),
    /// A case of a prelude enum.
    Enum(u16, u16),
    /// A case of an enum whose cases carry values, with its values in the case's
    /// order (none for a case that carries nothing: `until: Until = .arrived`)
    /// [A3]; a var may start at a case with its values written out
    /// (`var phase: Phase = .running(3)`) [Q45; the owner's decision, 2026-12-05].
    Case(u16, Vec<Const>),
    /// A part of the entity's model, by name.
    Part(String),
    /// `none`: an optional var that starts empty [F1].
    None,
    /// `[:]`: a map that starts with nothing in it [A5].
    Empty,
    /// A list written out, each item its own constant: a `let` list setting
    /// (`let liked: [Item] = [@base:diamond, @base:glass_bead]`) [T3; rung 12,
    /// decided A under the owner's delegation, 2026-11-16].
    List(Vec<Const>),
    /// A struct written out, each field's value in the struct's declared order,
    /// those left out at their defaults: a struct setting (`let rule: Rule =
    /// Rule(count: 3, delay: 2s)`) [the owner's decision, 2026-12-05].
    Struct(Vec<Const>),
}

impl Const {
    pub fn float(x: f64) -> Const {
        Const::Float(x.to_bits())
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Const::Float(b) => Some(f64::from_bits(*b)),
            _ => None,
        }
    }
}

/// The assets a mod can name: its own and its dependencies', by key, each with the
/// kinds it is (`item`, `sound`, `tag`).
///
/// One key may be several kinds: the host keeps a registry per kind, so an item and
/// a sound may both be `game:coin`, and the build's own bookkeeping (which archetype
/// players join as, what each archetype carries) is kept under kinds of its own
/// beside the real ones. Holding one kind per key made the last entry read win, so
/// a build's outcome followed the order its data files were read in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Assets {
    kinds: BTreeMap<String, std::collections::BTreeSet<String>>,
    /// Entries (key, kind) only a mod this one does not depend on declares, and
    /// that mod's id: the build can see them (the mod was given with `--with`),
    /// and naming one is an error, since the engine would refuse it.
    strangers: BTreeMap<(String, String), String>,
    /// What the host keeps of the assets beyond their keys and kinds, by type
    /// ([`crate::asset_ext`]): read by its dialect's rules, never by the core's.
    data: crate::asset_ext::AssetExt,
    /// Keys entries were released under (their data's `was: [..]`), `(old key,
    /// kind)` to the key now: the engine resolves an old key to the entry with a
    /// warning, and so does the checker (P0449) [X6, renamed data keys].
    renames: BTreeMap<(String, String), String>,
}

impl Assets {
    /// `old`, a key an entry of `kind` was released under, names `key` now.
    pub fn add_rename(&mut self, kind: &str, old: impl Into<String>, key: impl Into<String>) {
        self.renames
            .insert((old.into(), kind.to_string()), key.into());
    }

    /// The key `old` names now, when it is no key itself but a key an entry was
    /// released under.
    pub fn renamed(&self, old: &str) -> Option<&str> {
        if self.kinds.contains_key(old) {
            return None;
        }
        self.renames
            .range((old.to_string(), String::new())..)
            .take_while(|((o, _), _)| o == old)
            .map(|(_, key)| key.as_str())
            .next()
    }

    /// [`Assets::renamed`], for an entry of `kind`.
    pub fn renamed_as(&self, old: &str, kind: &str) -> Option<&str> {
        if self.has(old, kind) {
            return None;
        }
        self.renames
            .get(&(old.to_string(), kind.to_string()))
            .map(String::as_str)
    }

    /// Every `(kind, old key, key now)`.
    pub fn renames(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.renames
            .iter()
            .map(|((old, kind), key)| (kind.as_str(), old.as_str(), key.as_str()))
    }

    /// The host's asset data of type `T`, if it keeps any.
    pub fn data<T: crate::asset_ext::AssetData>(&self) -> Option<&T> {
        self.data.get()
    }

    /// The host's asset data of type `T`, to change: empty if it kept none.
    pub fn data_mut<T: crate::asset_ext::AssetData>(&mut self) -> &mut T {
        self.data.get_mut()
    }

    /// `key` is (also) a `kind`.
    pub fn add(&mut self, kind: &str, key: impl Into<String>) {
        self.kinds
            .entry(key.into())
            .or_default()
            .insert(kind.to_string());
    }

    /// Everything `other` holds, too.
    pub fn extend(&mut self, other: &Assets) {
        for (key, kind) in other.iter() {
            self.add(kind, key);
        }
        for (kind, old, key) in other.renames() {
            self.add_rename(kind, old, key);
        }
        for ((key, kind), mod_id) in &other.strangers {
            self.set_stranger(kind, key, mod_id);
        }
        self.data.merge(&other.data);
    }

    /// `key` as a `kind` is declared only by mod `mod_id`, which the mod being
    /// built does not list as a dependency.
    pub fn set_stranger(&mut self, kind: &str, key: &str, mod_id: &str) {
        self.strangers
            .insert((key.to_string(), kind.to_string()), mod_id.to_string());
    }

    /// The mod that declares `key` as a `kind`, when the mod being built does not
    /// depend on it.
    pub fn stranger(&self, key: &str, kind: &str) -> Option<&str> {
        self.strangers
            .get(&(key.to_string(), kind.to_string()))
            .map(String::as_str)
    }

    /// The kinds `key` is, in name order; none when there is no such key.
    pub fn kinds_of(&self, key: &str) -> impl Iterator<Item = &str> {
        self.kinds
            .get(key)
            .into_iter()
            .flat_map(|kinds| kinds.iter().map(String::as_str))
    }

    /// Whether `key` is a `kind`.
    pub fn has(&self, key: &str, kind: &str) -> bool {
        self.kinds.get(key).is_some_and(|k| k.contains(kind))
    }

    /// Every key, once.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.kinds.keys().map(String::as_str)
    }

    /// Every `(key, kind)`, in key order then kind order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.kinds
            .iter()
            .flat_map(|(key, kinds)| kinds.iter().map(move |kind| (key.as_str(), kind.as_str())))
    }

    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }

    /// Whether every narrowed handle's carrier carries the mod's `unit`: an entry of
    /// asset kind `kind` names it (`<namespace>:<unit in snake case>`). `kind` is the
    /// asset kind that plays the profile's
    /// [`AssetRole::NarrowedCarries`](patina_host::roles::AssetRole) (Manifold's
    /// `player_component`, the archetype players join as) [C2].
    pub fn narrowed_carry(&self, kind: &str, unit: &str) -> bool {
        let snake = crate::items::snake(unit);
        self.iter()
            .any(|(key, k)| k == kind && key.split_once(':').is_some_and(|(_, c)| c == snake))
    }

    /// Read a catalog: one `kind key` per line, `#` comments.
    pub fn parse(text: &str) -> Assets {
        let mut assets = Assets::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((kind, key)) = line.split_once(char::is_whitespace) {
                assets.add(kind, key.trim());
            }
        }
        assets
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VarSig {
    pub name: String,
    pub name_range: TextRange,
    pub ty: Ty,
    pub audience: Audience,
    pub init: Const,
    /// Its old names, newest first: `var load = 0.0 was items_on_belt` [O5].
    pub was: Vec<String>,
    /// `pub var`: other mods read it, through the function its mod makes for it
    /// [C3, X4; K2b].
    pub public: bool,
    /// `var hill: Zone? = none`: the unit (the mod's or a dependency's) on the
    /// entity it keeps, and where its name is written [M1]. Kept as an `Entity?` is
    /// (`ty`), by the entity's lasting id, `none` once it is gone; code reads it as
    /// the unit on that entity.
    pub held: Option<(String, TextRange)>,
    /// A persist modifier is written before it (the toy host's `saved var`): the
    /// host keeps its value outside the running instance, and a new instance starts
    /// from it ([`patina_host::surface::ModifierClass::Persist`]).
    pub persist: bool,
}

/// `upgrade(old) { … }`: how a saved copy of the unit from an older release
/// becomes this one [O5].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpgradeSig {
    /// The old record's name: `old`.
    pub old: String,
    pub old_range: TextRange,
    /// The `upgrade` keyword.
    pub keyword_range: TextRange,
    /// Its place among the unit's members (for the body query).
    pub member_index: usize,
    /// The vars an upgrade can read from an older copy (`old.time_left`), each
    /// with the type it had in the newest earlier version that saved it. The build
    /// fills it from its shape ledger; empty until then.
    pub old_fields: Vec<(String, Ty)>,
    /// The vars an older copy has that an upgrade can't read, each with the type
    /// the newest earlier version that saved it wrote in the ledger (`[int]`): a
    /// list, a map, an optional, a handle. Filled with [`UpgradeSig::old_fields`].
    pub old_unread: Vec<(String, String)>,
    /// The old fields its body reads (`old.phase`), each once. The build fills it
    /// once the body is checked; empty until then [versioning-2].
    pub reads: Vec<String>,
    /// The unit writes another `upgrade` after this one (P0960): what its host can't
    /// carry of an upgrade is said once the unit has one.
    pub again: bool,
}

/// A setting (`let` in a unit): tuned per entity in the inspector, read by code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingSig {
    pub name: String,
    pub name_range: TextRange,
    pub ty: Ty,
    pub init: Const,
    /// The default as written (the token a "plain number" mistake points at).
    pub init_range: TextRange,
    pub init_text: String,
    /// Whether the default is a number with no unit, other than `0`.
    pub plain_number: bool,
    /// The comment at the end of the line: its tooltip [E6].
    pub tooltip: Option<String>,
    /// The units what it points at must carry, as written: `Enemy` of
    /// `let goblin: Prefab with Enemy`, and `Button` of `let lever: Button` (a placed
    /// thing that carries the mod's `Button`) [M1, C2].
    pub with: Vec<(String, TextRange)>,
    /// The type as it is written, when the setting points at a placed thing
    /// (`Marker`, `Button`): the name may be one of the mod's units, which only
    /// the whole mod can say ([`placed_things`]).
    pub named: Option<(String, TextRange)>,
    /// The written type is one of the mod's units (`let lever: Button`): a
    /// placed thing carrying it, whose events a handler may hear
    /// (`on lever.pressed`) [T7]. Set by [`placed_things`].
    pub carries: bool,
    /// A range as its type (`0.0..0.2`, `0..100 step 5`): a slider's ends and its
    /// notches, in canonical units [E6].
    pub range: Option<SettingRange>,
    /// `pub let`: other mods' code reads it [X4].
    pub public: bool,
    /// It points at a placed thing an editor picks in the viewport (`let hill: Zone`,
    /// `let road: Path`, `let lever: Button`), not a team [M1]: the engine's
    /// `Reference`, which protects what it points at from code's despawns and is
    /// cleared when the thing is destroyed. Read unset, it fails the run naming it.
    pub placed: bool,
    /// Its old names, newest first: `let reach = 4m was range`, so a placed thing's
    /// saved value of it carries over [A1; the owner's decision, 2026-12-05].
    pub was: Vec<String>,
}

/// A setting's range [E6]: inclusive ends and the notches values snap to, counted
/// from the low end. Each is a constant of the setting's type (an int for a
/// whole-number range, a float in canonical units otherwise).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SettingRange {
    pub low: Const,
    pub high: Const,
    pub step: Option<Const>,
    /// Where it is written, and as written: `0..100 step 5`.
    pub at: TextRange,
    pub text: String,
}

impl SettingRange {
    /// The ends and the step as numbers, in canonical units.
    pub fn bounds(&self) -> (f64, f64, Option<f64>) {
        (
            const_number(&self.low).unwrap_or(0.0),
            const_number(&self.high).unwrap_or(0.0),
            self.step.as_ref().and_then(const_number),
        )
    }
}

/// An int or a float constant as a number.
pub fn const_number(c: &Const) -> Option<f64> {
    match c {
        Const::Int(n) => Some(*n as f64),
        Const::Float(b) => Some(f64::from_bits(*b)),
        _ => None,
    }
}

/// `needs hinge: Hinge`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeedSig {
    pub name: String,
    pub name_range: TextRange,
    pub unit: String,
    pub unit_range: TextRange,
}

/// `event opened`, or `pub event opened` (other mods hear it too) [X4].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventDecl {
    pub name: String,
    pub name_range: TextRange,
    pub public: bool,
    /// The values it carries, in order: `by: Entity` of `event died(by: Entity)`.
    /// They travel as a trait call's arguments do.
    pub params: Vec<(String, Ty)>,
    /// `sync event`, `sync(owner) event`: who else hears its raises, on their own
    /// machines [C9]. None: the server only.
    pub synced: Option<Audience>,
}

/// A conserved type of the mod: a declaration of a kind of the `conserved` class
/// (Manifold's `pub amount Coins`) [O7].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConservedSig {
    pub name: String,
    pub name_range: TextRange,
    pub public: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandlerParam {
    /// The name its body reads.
    pub name: String,
    pub name_range: TextRange,
    /// The label a call writes, when it is not the name: `for` of a function's
    /// `for length: time`, a label no body can read [C12].
    pub label: Option<String>,
    /// The type the handler sees: the filter when one is named, else the event's.
    pub ty: Ty,
    /// A narrower type than the event's: the handler runs only for those [D21].
    pub filter: Option<Ty>,
    /// The units a `with` clause requires (`Player with CoinPurse`): the
    /// handler runs only for entities that have them [C2].
    pub with: Vec<String>,
    /// Where a `with` clause would go: the end of the written type, or of the name.
    pub with_at: u32,
    /// Where each of [`Self::with`]'s names is written.
    pub with_ranges: Vec<TextRange>,
    /// A request's value the sender may leave out: what it is then [rung 13].
    pub default: Option<Const>,
    /// `d: Door`: a parameter that takes one of the mod's units, the unit
    /// on the entity a call passes, and where its name is written. Its `ty` is that
    /// unit's ([`Ty::Remote`]), set for the whole mod by
    /// [`unit_params`] [the owner's decision, 2026-12-05].
    pub held: Option<(String, TextRange)>,
}

impl HandlerParam {
    /// The label a call writes for it: its name, unless it has a label of its own.
    pub fn label(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandlerSig {
    pub event: String,
    pub event_id: BindingId,
    /// A script event of the mod instead of a host one: the unit that
    /// declares it and the event (`on hinge.opened` is `("Hinge", "opened")`).
    pub script: Option<(String, String)>,
    pub event_range: TextRange,
    pub params: Vec<HandlerParam>,
    /// `Counter.use`, or `LockedDoor.use(Player)` for a filtered one when the
    /// unit has several: the handler's identity across edits.
    pub qualified: String,
    /// The handler's place among its unit's members (for the body query).
    pub member_index: usize,
    /// `predicted on …`: it also runs on the presser's machine, at once; the
    /// `predicted` keyword's range [P2].
    pub rollback: Option<TextRange>,
    /// The input action it hears (`on press(@game:cast)`), by key [P1].
    pub action: Option<String>,
    /// The setting whose placed thing raises the event it hears
    /// (`on start_button.pressed`), by its index: the handler runs for that thing's
    /// event alone [T7].
    pub source: Option<usize>,
    /// `on every 0.5s`: a timer, and how often as it is written [T5]. Its code is a
    /// function of the unit that waits and runs again ([`FnSig::timer`]), which
    /// this handler starts once for each entity; nothing else runs it.
    pub every: Option<String>,
    /// How long a timer's interval is, when it is folded from literals, the unit's
    /// settings, `*` and `/` ([`crate::interval::Interval::of`]): what a data-only
    /// host times the timer by. `None` for any other handler, and for an interval
    /// its host works out itself (Manifold's engine reads the text).
    pub interval: Option<crate::interval::Interval>,
    /// `on request sell(…)`: a request players send, by its name [A7]. Its first
    /// parameter is who sent it; the others are the values it carries.
    pub call_name: Option<String>,
    /// The host's data on the handler, as a unit's ([`crate::kinds::KindData`]):
    /// Manifold keeps how the engine runs a block's `on every` [B4].
    pub ext: crate::kinds::UnitExt,
}

impl HandlerSig {
    /// How the engine and diagnostics name it: `FrostStaff.on press(@game:cast)`.
    pub fn display_name(&self, unit: &str) -> String {
        match &self.action {
            Some(a) => format!("{unit}.on {}(@{a})", self.event),
            None => format!("{unit}.on {}", self.event),
        }
    }

    /// The handler's filter: the narrower type a parameter names (an engine
    /// event's first value, a gift's giver, or a value of one of the mod's own
    /// events, P0503).
    pub fn filter(&self) -> Option<Ty> {
        self.params.iter().find_map(|p| p.filter)
    }
}

/// A function of a unit: `pub fn toggle()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnSig {
    pub name: String,
    pub name_range: TextRange,
    pub public: bool,
    /// `internal fn`: every unit of its mod may call it, and no other mod;
    /// it isn't on the mod's surface, and the engine refuses another mod's call.
    pub internal: bool,
    pub params: Vec<HandlerParam>,
    pub ret: Ty,
    /// What it fails with: `fails AmountError` [A1].
    pub fails: Option<Ty>,
    /// The amount type its body mints (`Coins.mint(…)`), for messages.
    pub mints: Option<String>,
    /// `Hinge.toggle`.
    pub qualified: String,
    pub member_index: usize,
    /// It pauses: it waits itself, or calls a function that does, so its caller
    /// waits with it [M3]. Set for the whole mod by [`crate::waits::settle`].
    pub waits: bool,
    /// Its body has a `wait` of its own.
    pub waits_itself: bool,
    /// The calls it makes, as written: `count_down()` (its own unit's),
    /// `hinge.toggle()` (a needed one's), `b.toll()` (through a value), for
    /// [`crate::waits::mark_waits`].
    pub calls: Vec<crate::waits::CallTo>,
    /// The body of handler `i` of the unit, when that handler's code may wait:
    /// the handler starts this function, which runs as a task [M2].
    pub of_handler: Option<usize>,
    /// Where its result's type is written (its name, when it gives nothing back).
    pub ret_range: TextRange,
    /// Its first `wait`, when its own code has one.
    pub wait_at: Option<TextRange>,
    /// `acts`: a struct's function offering a trait's function that may change the
    /// world [Q5]. Every other struct function computes only [H3].
    pub acts: bool,
    /// A trait's default, which this unit did not write itself [X3]: the
    /// trait whose function `name` gives the code.
    pub default_of: Option<DefaultOf>,
    /// The code of an `on every` timer [T5], and how long its interval is now: what
    /// the engine's timer runs each time it is due. The index is of its handler.
    pub timer: Option<usize>,
    /// It gives the value of a var or a setting of its unit and does nothing
    /// else: how another entity's is read (`foe.Health.current`). Made for each one
    /// the mod's code reads that way ([`remote_reads`]); no source names it.
    pub getter: Option<Got>,
    /// It makes one call on an entity, and is started to make it when that entity
    /// exists: a call that gives nothing, made on what the run has just spawned
    /// ([`held_calls`]). Its first parameter is the entity, the rest the call's own.
    pub held: Option<Held>,
    /// Its last parameter takes any number of values (`values: ..int`), given bare
    /// and seen inside as a list [C12].
    pub rest: bool,
    /// The host's surface marks its line carries (`predicted`), by their words, as
    /// the profile declares them ([`patina_host::surface::MarkDecl`]): a
    /// dependency's, read back from its surface. The mod's own are its dialect's to
    /// work out ([`crate::dialect::ModOutputs::marks`]).
    pub marks: Vec<String>,
}

/// The call a held function makes ([`FnSig::held`]), on the entity it is given.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Held {
    /// A function of one of the mod's units on it: `foe.Enemy.mark()`.
    Unit { unit: String, func: String },
    /// A function the host gives it, through something it has (`PathFollower` of
    /// `foe.PathFollower.follow(road)`) or on itself (`foe.despawn()`).
    Host { part: Option<String>, func: String },
}

impl Held {
    /// The held function's name: `held#PathFollower.follow`.
    pub fn name(&self) -> String {
        match self {
            Held::Unit { unit, func } => format!("held#{unit}.{func}"),
            Held::Host {
                part: Some(part),
                func,
            } => format!("held#{part}.{func}"),
            Held::Host { part: None, func } => format!("held#{func}"),
        }
    }
}

/// What a getter gives ([`FnSig::getter`]): a var or a setting of its unit, by
/// its index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Got {
    Var(usize),
    Setting(usize),
    /// Not a getter: the function changes var `.0` by its one value, the way `.1`
    /// does (`None` sets it), for another unit of its mod [C3].
    Set(usize, Option<crate::thir::BinOp>),
}

/// The start of the name of the hidden var a timer's paused call was kept in, when
/// a timer was a paused call (before the engine had timers of its own). No timer
/// has one now; a mod saved then may still have the field, and the reload check
/// says nothing of its going.
pub const TIMER_VAR: &str = "every__";

/// Where a default's code is: the file that declares its trait and the trait's
/// name.
///
/// A default runs in the mod that declares its trait [X3; stage 39, the owner's
/// decision, 2026-12-09]. An offerer in that mod has the default compiled in as its
/// own function (`in_its_mod` false, its code read from `file`). An offerer in
/// another mod has a *forward* instead (`in_its_mod` true): a function of no code of
/// its own, whose call goes through the host to the trait's mod, where the default
/// runs with the offerer as its receiver ([`crate::made::forward`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DefaultOf {
    pub file: String,
    pub trait_name: String,
    /// The default runs in the trait's own mod, another than the offerer's: this
    /// function forwards its call there.
    pub in_its_mod: bool,
    /// The trait's function it is the default of (a defaults holder's function is
    /// named apart from it, [`crate::defaults`]).
    pub function: String,
}

impl DefaultOf {
    /// Whether the function is the trait's code, compiled in the offerer's mod (the
    /// trait's own): one whose body is the default's syntax.
    pub fn compiled_here(&self) -> bool {
        !self.in_its_mod
    }
}

/// What holds a set of functions: a unit of one of the host's kinds (a unit, a
/// block type: declared by the host's surface profile), or a struct or an extended
/// type, whose functions only compute and are reached through a value
/// (`pull.step(…)`, `entity.motion.pull(…)`), or a file's top-level functions. The
/// checker and the lowering treat each as a holder of functions; only a host kind's
/// units become parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Holder {
    /// A declaration of one of the host's kinds ([`crate::kinds`]): its members run on
    /// what the kind's class says (an entity, a handle, no entity).
    Kind(KindId),
    /// A struct's functions: the struct value is their `self` [A4].
    Struct(Ty),
    /// Functions added to a type with `extend`: the value is their `self`.
    Extend(Ty),
    /// The functions and constants written at the top of one file [D4]: any of the
    /// mod's code calls and reads them by their bare names. Its functions take no
    /// `self` and run on no entity; its constants are its `consts`.
    Free,
}

impl Holder {
    /// The type of `self` in the holder's functions, if they have one.
    pub fn self_ty(self) -> Option<Ty> {
        match self {
            Holder::Kind(_) | Holder::Free => None,
            Holder::Struct(t) | Holder::Extend(t) => Some(t),
        }
    }

    /// The host kind it is a unit of, if it is one.
    pub fn kind(self) -> Option<KindId> {
        match self {
            Holder::Kind(k) => Some(k),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitSig {
    pub name: String,
    pub name_range: TextRange,
    pub file: String,
    pub vars: Vec<VarSig>,
    pub settings: Vec<SettingSig>,
    pub needs: Vec<NeedSig>,
    pub events: Vec<EventDecl>,
    pub fns: Vec<FnSig>,
    pub handlers: Vec<HandlerSig>,
    /// Its `upgrade(old)`, if it has one [O5].
    pub upgrade: Option<UpgradeSig>,
    /// What it is: a unit of a host kind, or a struct's or an extended type's
    /// functions.
    pub holder: Holder,
    /// A side modifier that puts it on the local side (Manifold's `client
    /// unit`): the word, if written [P6].
    pub local_side: Option<TextRange>,
    /// The side its code runs on: its kind's side ([`crate::surface::Words::kind_side`]),
    /// or the side a modifier puts it on. The authority's for anything else.
    pub side: SideRole,
    /// The traits it says it offers (`component Conveyor: Freezable`), each by its
    /// index in the prelude's traits, with where it is named [X3].
    pub offers: Vec<(u16, TextRange)>,
    /// Whether it names a trait that isn't there (P0421): its functions' `acts`
    /// then can't be judged, so P0444 says nothing [trait-remainders].
    pub unknown_offers: bool,
    /// What the host keeps of a unit of one of its kinds, beyond what the core reads
    /// (Manifold's block definition [B1, B2], an item's merge rules [O6; items-1]):
    /// filled by its dialect's [`crate::dialect::Dialect::item`] as the declaration
    /// is read.
    pub ext: UnitExt,
    /// `pub component`: another mod's code, and the host's data files another mod
    /// writes, may name its `pub` functions [X4].
    pub public: bool,
    /// A dependency's `pub component`, by that mod's id, as its surface declares it:
    /// its `pub` functions' signatures, which the mod's code calls on another
    /// entity through the host (X4). None for the mod's own.
    pub foreign: Option<String>,
    /// A dependency's unit: the `internal fn`s its surface names (`// internal
    /// fn tell`), which its own mod calls and a dependent can't (P0230). Empty for
    /// the mod's own.
    pub internal_fns: Vec<String>,
    /// The type a declaration of a `for` kind is for, as written (`Hinge` of
    /// Manifold's `gizmo for Hinge`) [E5]. None for anything else.
    pub for_type: Option<(String, TextRange)>,
    /// A glue mod's `extend dep.Component: Trait { … }`: the dependency's unit
    /// it adds functions to, and offers the traits for [X3; crossmod-1 G]. Its
    /// holder is `Extend(Remote(c))` once [`glue_targets`] finds the unit.
    pub glue_for: Option<Glue>,
    /// The constants written at the top of the file (`let`), for a [`Holder::Free`]
    /// [D4]. Each is its value, which code reads in place. Empty for anything else.
    pub consts: Vec<SettingSig>,
    /// The names a member declaration the parser couldn't read may have meant
    /// (`pocket_money` of `let pocket money = 5`): the syntax error is said there,
    /// so a use of one of these names is no second error.
    pub misnamed: Vec<String>,
}

/// What a glue mod's `extend` names [X3; crossmod-1 G].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Glue {
    /// The unit's name, and where it is written.
    pub name: String,
    pub at: TextRange,
    /// The dependency it is qualified by (`beltworks` of `beltworks.Conveyor`).
    pub module: Option<String>,
    /// The traits it offers for that unit, as written.
    pub traits: Vec<(String, TextRange)>,
    /// The type key of the dependency's `pub` per-handle unit it names (Manifold's
    /// `pub block`), as that mod's surface names it, when it names one and not a unit
    /// on a carrier: its offers are declared under that type's offer id [X3; the
    /// owner's decision, 2026-12-05]. Set by [`glue_targets`].
    pub handle_key: Option<String>,
}

impl UnitSig {
    /// The word a message says for this unit: its kind's word in `prelude`'s profile
    /// (`component` or `block` on Manifold, `actor` on the toy), else the host's noun
    /// for a unit ([`crate::surface::Words::noun`]).
    pub fn noun<'p>(&self, prelude: &'p HostPrelude) -> &'p str {
        self.holder
            .kind()
            .and_then(|k| k.word(prelude.words().0))
            .unwrap_or_else(|| prelude.words().noun("holder"))
    }

    /// Its name in its own mod: `Conveyor` of a dependency's unit the mod holds
    /// as `beltworks.Conveyor` ([`HostPrelude::dep_units`]) [X1].
    pub fn local_name(&self) -> &str {
        match &self.foreign {
            Some(_) => self.name.rsplit('.').next().unwrap_or(&self.name),
            None => &self.name,
        }
    }
    /// The host kind it is a unit of, if it is one.
    pub fn kind(&self) -> Option<KindId> {
        self.holder.kind()
    }
    /// The class of the host kind it is a unit of, if it is one.
    pub fn class(&self) -> Option<KindClass> {
        self.kind().map(KindId::class)
    }
    /// Whether it is a unit of a host kind of `class`.
    pub fn is(&self, class: KindClass) -> bool {
        self.class() == Some(class)
    }
    /// A unit attached to entities, one copy for each entity that carries it (a
    /// unit).
    pub fn is_attached(&self) -> bool {
        self.is(KindClass::Attached)
    }
    /// A file's top-level functions and constants [D4].
    pub fn is_free(&self) -> bool {
        self.holder == Holder::Free
    }
    /// The top-level constant `name` [D4].
    pub fn constant(&self, name: &str) -> Option<&SettingSig> {
        self.consts.iter().find(|s| s.name == name)
    }
    /// Code that runs on the editor side only (Manifold's brushes and gizmos) [E1].
    pub fn on_editor(&self) -> bool {
        self.side == SideRole::Editor
    }
    /// What the host runs on its own: an attached or a per-handle unit, each with
    /// handlers and an offer table of its own.
    pub fn runs(&self) -> bool {
        matches!(
            self.class(),
            Some(KindClass::Attached | KindClass::PerHandle)
        )
    }
    pub fn var(&self, name: &str) -> Option<(usize, &VarSig)> {
        self.vars.iter().enumerate().find(|(_, v)| v.name == name)
    }
    pub fn setting(&self, name: &str) -> Option<(usize, &SettingSig)> {
        self.settings
            .iter()
            .enumerate()
            .find(|(_, s)| s.name == name)
    }
    pub fn need(&self, name: &str) -> Option<(usize, &NeedSig)> {
        self.needs.iter().enumerate().find(|(_, n)| n.name == name)
    }
    pub fn func(&self, name: &str) -> Option<(usize, &FnSig)> {
        self.fns.iter().enumerate().find(|(_, f)| f.name == name)
    }
    pub fn event(&self, name: &str) -> Option<(usize, &EventDecl)> {
        self.events.iter().enumerate().find(|(_, e)| e.name == name)
    }
    /// Where a member of this name is declared, of any kind.
    pub fn member_range(&self, name: &str) -> Option<TextRange> {
        self.var(name)
            .map(|(_, v)| v.name_range)
            .or_else(|| self.setting(name).map(|(_, s)| s.name_range))
            .or_else(|| self.need(name).map(|(_, n)| n.name_range))
            .or_else(|| self.func(name).map(|(_, f)| f.name_range))
            .or_else(|| self.event(name).map(|(_, e)| e.name_range))
            .or_else(|| self.constant(name).map(|s| s.name_range))
    }
}

/// One file's items.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileItems {
    pub units: Vec<UnitSig>,
    pub conserved: Vec<ConservedSig>,
    pub diagnostics: Vec<Diagnostic>,
}

impl FileItems {
    /// A hash of the items' shape: names, types, audiences, starting values, handler
    /// and function headers. Ranges and bodies are left out.
    pub fn shape(&self) -> u64 {
        let mut h = FNV_OFFSET;
        let mut put = |s: &str| h = fnv1a(s.as_bytes(), fnv1a(b"\x1f", h));
        for a in &self.conserved {
            put(&format!("conserved {} {}", a.name, a.public));
        }
        for c in &self.units {
            put("unit");
            put(&c.name);
            put(&format!("{:?} {:?}", c.holder, c.side));
            // The host's kind data: what it declares, its places left out as every
            // place is here.
            let (mut what, mut places) = (Fnv(FNV_OFFSET), Fnv(FNV_OFFSET));
            c.ext.shape(&mut what, &mut places);
            put(&what.0.to_string());
            for v in &c.vars {
                put(&v.name);
                put(&format!("{:?}{:?}{:?}", v.ty, v.audience, v.init));
            }
            for s in &c.settings {
                put(&s.name);
                put(&format!("{:?}{:?}", s.ty, s.init));
            }
            for s in &c.consts {
                put(&format!("const {}", s.name));
                put(&format!("{:?}{:?}", s.ty, s.init));
            }
            for n in &c.needs {
                put(&format!("needs {} {}", n.name, n.unit));
            }
            for e in &c.events {
                put(&format!("event {} {}", e.name, e.public));
            }
            for f in &c.fns {
                put(&f.qualified);
                put(&format!(
                    "{} {:?} {:?} {:?} {} {:?}",
                    f.public, f.ret, f.fails, f.mints, f.waits_itself, f.calls
                ));
                for p in &f.params {
                    put(&format!("{}:{:?}", p.name, p.ty));
                }
            }
            for hd in &c.handlers {
                put(&hd.qualified);
                put(&format!("{:?} {}", hd.script, hd.rollback.is_some()));
                for p in &hd.params {
                    put(&p.name);
                    put(&format!("{:?}{:?}{:?}", p.ty, p.filter, p.with));
                }
            }
        }
        for d in &self.diagnostics {
            put(d.code);
            put(&d.message);
        }
        h
    }
}

/// FNV-1a as a [`std::hash::Hasher`]: what a unit's kind data is hashed with in
/// [`FileItems::shape`].
struct Fnv(u64);

impl std::hash::Hasher for Fnv {
    fn write(&mut self, bytes: &[u8]) {
        self.0 = fnv1a(bytes, self.0);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

fn is_capitalized(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

/// What the items stage reads besides the file: the host's surface and the assets.
pub struct ItemCx<'a> {
    pub prelude: &'a HostPrelude,
    pub assets: &'a Assets,
    pub src: &'a str,
    /// The mod's amount types, from every file (`pub amount Coins`), by index.
    pub conserved: &'a [String],
    /// The file being read: what its `import`s name is its own [X1].
    pub file: &'a str,
    /// The host's checker rules: asked at each step of reading a declaration of one
    /// of its kinds ([`crate::dialect::Dialect::item`]).
    pub dialect: &'a dyn crate::dialect::Dialect,
}

impl ItemCx<'_> {
    /// The host's words ([`crate::surface::Words`]).
    pub fn words(&self) -> crate::surface::Words<'_> {
        self.prelude.words()
    }

    /// A written type, `T?` included: `None` (reported) when it names nothing.
    pub fn type_ref(&self, t: ast::TypeRef<'_>, diags: &mut Vec<Diagnostic>) -> Option<Ty> {
        written_type_in(self.prelude, self.file, self.conserved, t, diags)
            .filter(|ty| !ty.is_error())
    }

    /// A type named in source: a built-in, the prelude's, or one of the mod's amounts.
    pub fn ty(&self, name: &str) -> Option<Ty> {
        self.prelude.ty(name).or_else(|| {
            self.conserved
                .iter()
                .position(|a| a == name)
                .map(|i| Ty::Conserved(i as u16))
        })
    }
}

/// The amount types a file declares, before anything else is read: every file's
/// items see every amount of the mod.
pub fn conserved_of(tree: &SyntaxNode, host: Words<'_>) -> Vec<String> {
    ast::SourceFile::cast(tree)
        .map(|sf| {
            host.items(sf, KindClass::Conserved)
                .filter_map(|a| a.name().map(|n| n.text.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// The enums a file declares (`enum Phase { waiting, … }`): they join the prelude's,
/// so every file of the mod sees them.
pub fn enums_of(tree: &SyntaxNode) -> Vec<crate::prelude::EnumSig> {
    ast::SourceFile::cast(tree)
        .map(|sf| {
            sf.enums()
                .filter_map(|e| {
                    Some(crate::prelude::EnumSig {
                        name: e.name()?.text.clone(),
                        cases: e
                            .cases()
                            .filter_map(|c| c.name().map(|t| t.text.clone()))
                            .collect(),
                        public: e.is_pub(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A function for each call that a body makes, as a statement, on another entity
/// (`foe.PathFollower.follow(road)`, `e.Target.mark(7)`): when that entity was
/// spawned in this run it exists from the next tick, so the call is held and made
/// then, by this function started as a task [rung 9 §2.6; patina-1.0.md 167].
///
/// Found by how the code is written, on the names that can hold such an entity (see
/// [`made_carriers`]): the spawn's own local, an `Entity` parameter of a function of
/// the unit that one of them is handed to, an `Entity` var one is put in. So a
/// helper never handed a spawned entity (`start_for(user: Entity)`) costs nothing.
/// The callee must give nothing back, wait for nothing and not be able to fail, or
/// there is no such function and the call fails where it is made when the entity is
/// still to come.
pub fn held_calls(files: &[(&str, &SyntaxNode)], prelude: &HostPrelude, units: &mut [UnitSig]) {
    // What each unit calls that way, and each call's arguments: by the label
    // each is written with (none for the first, which is taken by its place).
    type Labels = Vec<Option<String>>;
    let mut found: Vec<(String, Held, Vec<Labels>)> = Vec::new();
    for (path, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for c in prelude.words().items(sf, KindClass::Attached) {
            let Some(owner) = c.name() else { continue };
            if !units
                .iter()
                .any(|x| x.name == owner.text && x.file == *path)
            {
                continue;
            }
            for (body, holders) in made_carriers(prelude, c, &prelude.carrier_makers()) {
                let on = |e: ast::Expr<'_>| matches!(e.kind(), ExprKind::Name(x) if holders.contains(&x.text.as_str()));
                for node in body.descendants() {
                    let Some(st) = ast::ExprStmt::cast(node) else {
                        continue;
                    };
                    let Some(ExprKind::Call {
                        callee: Some(callee),
                        args,
                    }) = st.expr().map(|e| e.kind())
                    else {
                        continue;
                    };
                    let ExprKind::Field {
                        base: Some(base),
                        name: Some(func),
                    } = callee.kind()
                    else {
                        continue;
                    };
                    let held = match base.kind() {
                        _ if on(base) => Held::Host {
                            part: None,
                            func: func.text.clone(),
                        },
                        ExprKind::Field {
                            base: Some(root),
                            name: Some(part),
                        } if on(root) => {
                            if units.iter().any(|x| x.is_attached() && x.name == part.text) {
                                Held::Unit {
                                    unit: part.text.clone(),
                                    func: func.text.clone(),
                                }
                            } else {
                                Held::Host {
                                    part: Some(part.text.clone()),
                                    func: func.text.clone(),
                                }
                            }
                        }
                        _ => continue,
                    };
                    let site: Labels = args
                        .iter()
                        .enumerate()
                        .map(|(k, a)| a.label().filter(|_| k > 0).map(|l| l.text.clone()))
                        .collect();
                    match found
                        .iter_mut()
                        .find(|(o, h, _)| *o == owner.text && *h == held)
                    {
                        Some((_, _, sites)) => sites.push(site),
                        None => found.push((owner.text.clone(), held, vec![site])),
                    }
                }
            }
        }
    }
    for (owner, held, sites) in found {
        // What the call takes, if it is one that can be held: each parameter, and
        // whether it is a host function's that defaults to `none`.
        let params: Option<Vec<(String, Ty, bool)>> = match &held {
            Held::Unit { unit, func } => units
                .iter()
                .find(|c| c.is_attached() && c.name == *unit)
                .and_then(|c| c.func(func))
                .filter(|(_, f)| f.public && f.ret == Ty::Unit && f.fails.is_none() && !f.waits)
                .map(|(_, f)| {
                    f.params
                        .iter()
                        .map(|p| (p.label().to_string(), p.ty, false))
                        .collect()
                }),
            Held::Host { part, func } => {
                let receiver = match part {
                    Some(part) => prelude
                        .member(prelude.carrier(), part)
                        .filter(|_| host_part(prelude, part))
                        .map(|m| m.result),
                    None => Some(prelude.carrier()),
                };
                receiver
                    .and_then(|r| prelude.member(r, func))
                    .filter(|m| m.kind == crate::prelude::MemberKind::Fn && m.result == Ty::Unit)
                    .map(|m| {
                        m.params
                            .iter()
                            .map(|p| (p.name.clone(), p.ty, p.default == Some(Const::None)))
                            .collect()
                    })
            }
        };
        let Some(mut params) = params else { continue };
        // A host function's last parameters that default to `none` and that no call
        // gives are not held: the held function hands `none` for them, so a mod that
        // never gives one is as it was before the parameter was added
        // (`follow(path, speed:)`, tier 1). Read by place, or by label, as a call's
        // arguments are bound.
        let given = sites
            .iter()
            .flat_map(|site| {
                site.iter().enumerate().map(|(k, label)| {
                    label
                        .as_ref()
                        .and_then(|l| params.iter().position(|(n, _, _)| n == l))
                        .unwrap_or(k)
                        + 1
                })
            })
            .max()
            .unwrap_or(0);
        let kept = params
            .iter()
            .rposition(|(_, _, none)| !none)
            .map_or(0, |i| i + 1)
            .max(given)
            .min(params.len());
        params.truncate(kept);
        let Some(c) = units.iter_mut().find(|c| c.name == owner) else {
            continue;
        };
        let name = held.name();
        if c.func(&name).is_some() {
            continue;
        }
        let at = c.name_range;
        let param = |name: String, ty: Ty| HandlerParam {
            name,
            name_range: at,
            label: None,
            ty,
            filter: None,
            with: Vec::new(),
            with_at: at.end,
            with_ranges: Vec::new(),
            default: None,
            held: None,
        };
        let mut all = vec![param("on#".to_string(), prelude.carrier())];
        all.extend(params.into_iter().map(|(n, ty, _)| param(n, ty)));
        let qualified = format!("{}.{name}", c.name);
        c.fns.push(FnSig {
            marks: Vec::new(),
            name,
            name_range: at,
            public: false,
            internal: false,
            params: all,
            ret: Ty::Unit,
            fails: None,
            mints: None,
            qualified,
            member_index: usize::MAX,
            // Started as a task, so it is one of the functions that can be.
            waits: true,
            waits_itself: true,
            calls: Vec::new(),
            of_handler: None,
            ret_range: at,
            wait_at: None,
            acts: false,
            default_of: None,
            timer: None,
            getter: None,
            held: Some(held),
            rest: false,
        });
    }
}

/// Each body of a unit, with the names in it that may hold an entity spawned
/// in this run, by how the code is written [patina-1.0.md 167]: a local bound to
/// what a member that makes a carrier gave (`makers`, by the value it is called on
/// and its name: Manifold's `world.spawn`); an `Entity` parameter of a function of the unit
/// that some call in the unit hands one of these names to (by position or by
/// label, through any number of such calls); an `Entity` var one of them is set to
/// (`made = foe`). A predicted handler's names count too: it can spawn only in
/// `server { }`, and the checker holds nothing outside it.
fn made_carriers<'a>(
    prelude: &HostPrelude,
    c: ast::KindItem<'a>,
    makers: &[(&str, &str)],
) -> Vec<(&'a SyntaxNode, Vec<&'a str>)> {
    // A carrier's type as written: the host's carrier handle (`Entity`, or an alias
    // of it) or `Entity with …`, not optional.
    let entity = |t: Option<ast::TypeRef<'_>>| {
        t.is_some_and(|t| {
            !t.optional()
                && t.name().is_some_and(|n| {
                    prelude.surface.types.handle(&n.text).map(|(_, r)| r)
                        == Some(patina_host::types::HandleRole::Carrier)
                })
        })
    };
    // The unit's `Entity` vars.
    let vars: Vec<&str> = c
        .members()
        .filter_map(|m| match m {
            Member::Var(v) if entity(v.ty()) => v.name().map(|n| n.text.as_str()),
            _ => None,
        })
        .collect();
    // Each body: its function's name and parameters (name, whether an `Entity`),
    // and the locals it binds to a carrier one of `makers` made.
    struct Body<'a> {
        node: &'a SyntaxNode,
        func: Option<&'a str>,
        params: Vec<(&'a str, bool)>,
        made: Vec<&'a str>,
    }
    let mut bodies: Vec<Body<'a>> = Vec::new();
    for member in c.members() {
        let (node, func, params): (_, _, Vec<(&str, bool)>) = match member {
            Member::Fn(f) => (
                f.body().map(|b| b.syntax()),
                f.name().map(|n| n.text.as_str()),
                f.params()
                    .filter_map(|p| p.name().map(|n| (n.text.as_str(), entity(p.ty()))))
                    .collect(),
            ),
            Member::Handler(h) => (h.body().map(|b| b.syntax()), None, Vec::new()),
            _ => continue,
        };
        let Some(node) = node else { continue };
        let mut made = Vec::new();
        for n in node.descendants() {
            let Some(l) = ast::LetStmt::cast(n) else {
                continue;
            };
            let makes = l.init().is_some_and(|e| {
                matches!(e.kind(), ExprKind::Call { callee: Some(c), .. }
                    if matches!(c.kind(), ExprKind::Field { base: Some(b), name: Some(n) }
                        if matches!(b.kind(), ExprKind::Name(w)
                            if makers.contains(&(w.text.as_str(), n.text.as_str())))))
            });
            if let (true, Some(name)) = (makes, l.name()) {
                made.push(name.text.as_str());
            }
        }
        bodies.push(Body {
            node,
            func,
            params,
            made,
        });
    }
    // To a fixed point: the parameters (function, name) and vars handed a name that
    // may hold one.
    let mut params: Vec<(&str, &str)> = Vec::new();
    let mut held_vars: Vec<&str> = Vec::new();
    let holders = |b: &Body<'a>, params: &[(&str, &str)], held_vars: &[&'a str]| -> Vec<&'a str> {
        let mut out = b.made.clone();
        if let Some(f) = b.func {
            out.extend(
                b.params
                    .iter()
                    .filter(|(p, _)| params.contains(&(f, *p)))
                    .map(|(p, _)| *p),
            );
        }
        out.extend(held_vars.iter().copied());
        out
    };
    loop {
        let before = (params.len(), held_vars.len());
        for b in &bodies {
            let names = holders(b, &params, &held_vars);
            if names.is_empty() {
                continue;
            }
            let holds = |e: Option<ast::Expr<'_>>| {
                e.is_some_and(
                    |e| matches!(e.kind(), ExprKind::Name(x) if names.contains(&x.text.as_str())),
                )
            };
            for n in b.node.descendants() {
                if let Some(a) = ast::AssignStmt::cast(n) {
                    if a.op().is_some_and(|o| o.text == "=")
                        && holds(a.value())
                        && let Some(ExprKind::Name(v)) = a.place().map(|p| p.kind())
                        && let Some(v) = vars.iter().find(|x| **x == v.text)
                        && !held_vars.contains(v)
                    {
                        held_vars.push(v);
                    }
                    continue;
                }
                let Some(e) = ast::Expr::cast(n) else {
                    continue;
                };
                let ExprKind::Call {
                    callee: Some(callee),
                    args,
                } = e.kind()
                else {
                    continue;
                };
                let ExprKind::Name(f) = callee.kind() else {
                    continue;
                };
                let Some(target) = bodies.iter().find(|t| t.func == Some(f.text.as_str())) else {
                    continue;
                };
                for (i, arg) in args.iter().enumerate() {
                    if !holds(arg.value()) {
                        continue;
                    }
                    let param = match arg.label() {
                        Some(l) => target.params.iter().find(|(p, _)| *p == l.text),
                        None => target.params.get(i),
                    };
                    if let (Some((p, true)), Some(func)) = (param, target.func)
                        && !params.contains(&(func, *p))
                    {
                        params.push((func, p));
                    }
                }
            }
        }
        if (params.len(), held_vars.len()) == before {
            break;
        }
    }
    bodies
        .iter()
        .map(|b| (b.node, holders(b, &params, &held_vars)))
        .filter(|(_, names)| !names.is_empty())
        .collect()
}

/// The name of the function that reads var `var` for another entity's code.
pub fn getter_name(var: &str) -> String {
    format!("{var}#get")
}

/// A function for each var and setting of a unit that code reads on another
/// entity (`foe.Health.current`): the read is a call of it, as any call onto
/// another entity's unit is [C3]. Found by how the mod's code is written (a name, a
/// unit's name, one of its vars), in every file: a read no body turns out to
/// make costs one small function nobody calls.
pub fn remote_reads(files: &[&SyntaxNode], host: Words<'_>, units: &mut [UnitSig]) {
    let mut read: Vec<(String, String)> = Vec::new();
    // A `pub var` of a `pub` unit is read by other mods: its function is made
    // whether or not this mod reads it [K2b; the owner, 2026-11-20]. A dependency's
    // unit lists only those.
    for tree in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for c in host.items(sf, KindClass::Attached) {
            let is_pub = c.is_pub();
            let Some(name) = c.name().filter(|_| is_pub) else {
                continue;
            };
            for m in c.members() {
                // And a `pub let` [X4].
                let var = match m {
                    ast::Member::Var(v) if v.is_pub() => v.name(),
                    ast::Member::Setting(s) if s.is_pub() => s.name(),
                    _ => None,
                };
                if let Some(var) = var {
                    let pair = (name.text.clone(), var.text.clone());
                    if !read.contains(&pair) {
                        read.push(pair);
                    }
                }
            }
        }
    }
    for c in units.iter().filter(|c| c.foreign.is_some()) {
        let settings = c.settings.iter().filter(|s| s.public).map(|s| &s.name);
        for v in c.vars.iter().map(|v| &v.name).chain(settings) {
            let pair = (c.name.clone(), v.clone());
            if !read.contains(&pair) {
                read.push(pair);
            }
        }
    }
    // What a unit reads of one it needs by the name it gave it (`belt.load`),
    // and the `pub var`s other units of the mod change (`player.Wallet.coins
    // += 1`, `wallet.coins = 0`) [C3, X4].
    let mut written: Vec<(String, String, Option<crate::thir::BinOp>)> = Vec::new();
    for tree in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        let holders = [
            KindClass::Attached,
            KindClass::PerHandle,
            KindClass::PerHandleWithState,
        ]
        .into_iter()
        .flat_map(|class| host.items(sf, class))
        .map(|c| (c.name(), c.syntax()));
        for (holder, node) in holders {
            let needs: Vec<(String, String)> = holder
                .and_then(|h| {
                    units
                        .iter()
                        .find(|c| c.foreign.is_none() && c.name == h.text)
                })
                .map(|c| {
                    c.needs
                        .iter()
                        .map(|n| (n.name.clone(), n.unit.clone()))
                        .collect()
                })
                .unwrap_or_default();
            let needed = |base: ast::Expr<'_>| match base.kind() {
                ExprKind::Name(t) => needs
                    .iter()
                    .find(|(n, _)| *n == t.text)
                    .map(|(_, c)| c.clone()),
                ExprKind::Field {
                    name: Some(unit), ..
                } => Some(unit.text.clone()),
                _ => None,
            };
            for d in node.descendants() {
                if let Some(e) = ast::Expr::cast(d)
                    && let ExprKind::Field {
                        base: Some(base),
                        name: Some(member),
                    } = e.kind()
                    && matches!(base.kind(), ExprKind::Name(_))
                    && let Some(unit) = needed(base)
                {
                    let pair = (unit, member.text.clone());
                    if !read.contains(&pair) {
                        read.push(pair);
                    }
                }
                if let Some(a) = ast::AssignStmt::cast(d)
                    && let Some(place) = a.place()
                    && let ExprKind::Field {
                        base: Some(base),
                        name: Some(var),
                    } = place.kind()
                    && let Some(unit) = needed(base)
                    && let Some(op) = a.op().and_then(|o| set_op(&o.text))
                {
                    let w = (unit, var.text.clone(), op);
                    if !written.contains(&w) {
                        written.push(w);
                    }
                }
            }
        }
    }
    for tree in files {
        for node in tree.descendants() {
            let Some(e) = ast::Expr::cast(node) else {
                continue;
            };
            // `foe.Health.current`, and through an optional chain:
            // `foes.first?.Health.current`, `foe?.Health?.current`.
            let (ExprKind::Field {
                base: Some(base),
                name: Some(var),
            }
            | ExprKind::OptField {
                base: Some(base),
                name: Some(var),
            }) = e.kind()
            else {
                continue;
            };
            let (ExprKind::Field {
                name: Some(unit), ..
            }
            | ExprKind::OptField {
                name: Some(unit), ..
            }) = base.kind()
            else {
                continue;
            };
            let pair = (unit.text.clone(), var.text.clone());
            if !read.contains(&pair) {
                read.push(pair);
            }
        }
    }
    // What a function reads and changes of a unit it takes (`fn take(d: Door)`,
    // then `d.opens`), by the parameter's name [the owner's decision, 2026-12-05]: a
    // name that is no unit's makes nothing.
    for tree in files {
        for node in tree.descendants() {
            let Some(f) = ast::FnMember::cast(node) else {
                continue;
            };
            let mut taken: Vec<(String, String)> = f
                .params()
                .filter_map(|p| {
                    let t = p.ty()?;
                    if t.is_list() || t.is_map() || t.qualifier().is_some() {
                        return None;
                    }
                    let name = p.inner().or(p.name())?;
                    Some((name.text.clone(), t.name()?.text.clone()))
                })
                .collect();
            if taken.is_empty() {
                continue;
            }
            // And a name given one of them (`if let x = d`, `let x = d`).
            for d in node.descendants() {
                let bound = match (ast::IfStmt::cast(d), ast::LetStmt::cast(d)) {
                    (Some(i), _) => i.let_binding().and_then(|(n, v)| Some((n?, v?))),
                    (_, Some(l)) => l.name().zip(l.init()),
                    _ => None,
                };
                if let Some((name, value)) = bound
                    && let ExprKind::Name(from) = value.kind()
                    && let Some((_, c)) = taken.iter().find(|(p, _)| *p == from.text)
                {
                    let alias = (name.text.clone(), c.clone());
                    if !taken.contains(&alias) {
                        taken.push(alias);
                    }
                }
            }
            let unit = |base: ast::Expr<'_>| match base.kind() {
                ExprKind::Name(t) => taken
                    .iter()
                    .find(|(p, _)| *p == t.text)
                    .map(|(_, c)| c.clone()),
                _ => None,
            };
            for d in node.descendants() {
                if let Some(e) = ast::Expr::cast(d)
                    && let ExprKind::Field {
                        base: Some(base),
                        name: Some(var),
                    }
                    | ExprKind::OptField {
                        base: Some(base),
                        name: Some(var),
                    } = e.kind()
                    && let Some(c) = unit(base)
                {
                    let pair = (c, var.text.clone());
                    if !read.contains(&pair) {
                        read.push(pair);
                    }
                }
                if let Some(a) = ast::AssignStmt::cast(d)
                    && let Some(place) = a.place()
                    && let ExprKind::Field {
                        base: Some(base),
                        name: Some(var),
                    } = place.kind()
                    && let Some(c) = unit(base)
                    && let Some(op) = a.op().and_then(|o| set_op(&o.text))
                {
                    let w = (c, var.text.clone(), op);
                    if !written.contains(&w) {
                        written.push(w);
                    }
                }
            }
        }
    }
    for c in units.iter_mut().filter(|c| c.is_attached()) {
        for (_, var) in read.iter().filter(|(unit, _)| *unit == c.name) {
            let name = getter_name(var);
            let (got, ty, at) = match (c.var(var), c.setting(var)) {
                (Some((i, v)), _) => (Got::Var(i), v.ty, v.name_range),
                // A dependency's setting that isn't `pub` is its own [X4].
                (None, Some((i, s))) if c.foreign.is_none() || s.public => {
                    (Got::Setting(i), s.ty, s.name_range)
                }
                _ => continue,
            };
            if c.func(&name).is_some() || c.func(var).is_some() || ty.is_error() {
                continue;
            }
            // A dependency's is named by its mod, as its other functions are [X4].
            let qualified = match &c.foreign {
                Some(module) => format!("{module}::{}.{name}", c.local_name()),
                None => format!("{}.{name}", c.name),
            };
            // An amount read from another entity is how much it holds: reading it
            // moves nothing (`buyer.CoinPurse.balance < price`) [O7].
            let ty = match ty {
                Ty::Conserved(_) => Ty::Int,
                other => other,
            };
            c.fns.push(FnSig {
                marks: Vec::new(),
                name,
                name_range: at,
                public: true,
                internal: false,
                params: Vec::new(),
                ret: ty,
                fails: None,
                mints: None,
                qualified,
                member_index: usize::MAX,
                waits: false,
                waits_itself: false,
                calls: Vec::new(),
                of_handler: None,
                ret_range: at,
                wait_at: None,
                acts: false,
                default_of: None,
                timer: None,
                getter: Some(got),
                held: None,
                rest: false,
            });
        }
    }
    // A `pub var` another unit of its mod changes: a function of its own
    // unit that changes it, one for each way it is changed (`=`, `+=`, …), as
    // its own code would [C3]. Another mod's code never does (X4).
    for c in units
        .iter_mut()
        .filter(|c| c.is_attached() && c.foreign.is_none())
    {
        for (_, var, op) in written.iter().filter(|(unit, ..)| *unit == c.name) {
            let Some((i, v)) = c.var(var) else { continue };
            if !v.public || v.ty.is_error() || matches!(v.ty, Ty::Conserved(_)) {
                continue;
            }
            let name = setter_name(var, *op);
            if c.func(&name).is_some() {
                continue;
            }
            // `*=` and `/=` scale a float or a quantity by a plain number.
            let ty = match op {
                Some(crate::thir::BinOp::Mul | crate::thir::BinOp::FDiv) if v.ty.is_floating() => {
                    Ty::Float
                }
                _ => v.ty,
            };
            let at = v.name_range;
            c.fns.push(FnSig {
                marks: Vec::new(),
                qualified: format!("{}.{name}", c.name),
                name,
                name_range: at,
                public: true,
                internal: false,
                params: vec![HandlerParam {
                    name: "value".into(),
                    name_range: at,
                    label: None,
                    ty,
                    filter: None,
                    with: Vec::new(),
                    with_at: at.end,
                    with_ranges: Vec::new(),
                    default: None,
                    held: None,
                }],
                ret: Ty::Unit,
                fails: None,
                mints: None,
                member_index: usize::MAX,
                waits: false,
                waits_itself: false,
                calls: Vec::new(),
                of_handler: None,
                ret_range: at,
                wait_at: None,
                acts: false,
                default_of: None,
                timer: None,
                getter: Some(Got::Set(i, *op)),
                held: None,
                rest: false,
            });
        }
    }
}

/// The way an assignment changes its place: `None` for `=`, the operation for `+=`
/// and the rest.
fn set_op(text: &str) -> Option<Option<crate::thir::BinOp>> {
    use crate::thir::BinOp;
    Some(match text {
        "=" => None,
        "+=" => Some(BinOp::Add),
        "-=" => Some(BinOp::Sub),
        "*=" => Some(BinOp::Mul),
        "/=" => Some(BinOp::FDiv),
        _ => return None,
    })
}

/// The name of the function that changes a `pub var` for another unit of its
/// mod, the way `op` does ([`Got::Set`]): no source can write it [C3].
pub fn setter_name(var: &str, op: Option<crate::thir::BinOp>) -> String {
    use crate::thir::BinOp;
    let how = match op {
        None => "set",
        Some(BinOp::Add) => "add",
        Some(BinOp::Sub) => "sub",
        Some(BinOp::Mul) => "mul",
        Some(_) => "div",
    };
    format!("{var}#{how}")
}

/// The name of the parameter that tells a handler which placed thing raised the
/// event it hears ([`HandlerSig::source`]): no source can write it.
pub const SOURCE: &str = "source#";

/// The owner a handler of a trait's event names it by (`on Watched.changed`): the
/// trait, marked so no unit's name can be it [X3; crossmod-1 E1].
pub fn trait_owner(name: &str) -> String {
    format!("trait {name}")
}

/// The trait a handler's owner names, when the handler hears a trait's event.
pub fn owner_trait(owner: &str) -> Option<&str> {
    owner.strip_prefix("trait ")
}

/// What each handler of one of the mod's events is given [T7]: the event says what
/// its values are, and the handler names as many of them as it wants, from the
/// first. A type the handler wrote must be the event's. Only the whole mod knows
/// the event (another unit's, in another file), so the handlers' parameters
/// get their types here, and so do the functions the waiting ones became.
pub fn event_values(prelude: &HostPrelude, units: &mut [UnitSig]) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    let traits: Vec<&str> = prelude.traits.iter().map(|t| t.name.as_str()).collect();
    // The host's words for what the messages below name.
    let words = prelude.words();
    let replicate = words.modifier_word(ModifierClass::Replicate, "replicated");
    // Each event: whose it is, its name, and the values it carries.
    type Declared = (String, String, Vec<(String, Ty)>, bool);
    let declared: Vec<Declared> = units
        .iter()
        .flat_map(|c| {
            c.events.iter().map(|e| {
                (
                    c.name.clone(),
                    e.name.clone(),
                    e.params.clone(),
                    e.synced.is_some(),
                )
            })
        })
        .collect();
    for c in units.iter_mut() {
        let file = c.file.clone();
        let local_side = c.local_side.is_some();
        for hi in 0..c.handlers.len() {
            let h = &mut c.handlers[hi];
            let Some((owner, event)) = h.script.clone() else {
                continue;
            };
            // Client code hears an event only on the machines it reaches: a `sync`
            // event of a unit it needs [C9].
            if local_side
                && declared
                    .iter()
                    .any(|(o, e, _, synced)| *o == owner && *e == event && !synced)
            {
                out.push((
                    file.clone(),
                    Diagnostic::error(
                        "P0853",
                        h.event_range,
                        format!(
                            "`{owner}.{event}` stays on {}: {} hears an event marked `{replicate}`",
                            words.noun("authority"),
                            words.noun("local code")
                        ),
                    )
                    .help(format!(
                        "declare it `{replicate} event {event}` in `{owner}` for {} to hear it",
                        words.noun("local machines")
                    )),
                ));
                for p in &mut h.params {
                    p.ty = Ty::Error;
                }
                continue;
            }
            // A trait's event gives the thing that raised it [crossmod-1 E1]. It is
            // raised on the server.
            let of_trait = owner_trait(&owner).and_then(|t| traits.iter().rposition(|x| *x == t));
            if local_side && of_trait.is_some() {
                out.push((
                    file.clone(),
                    Diagnostic::error(
                        "P0853",
                        h.event_range,
                        format!(
                            "`{}` stays on {}: {} hears an event marked `{replicate}`",
                            h.event,
                            words.noun("authority"),
                            words.noun("local code")
                        ),
                    )
                    .help(format!(
                        "hear a trait's event in {}",
                        words.noun("authority code")
                    )),
                ));
                for p in &mut h.params {
                    p.ty = Ty::Error;
                }
                continue;
            }
            // Then the values the trait's event carries [trait events, 2026-12-04].
            let gives = match of_trait {
                Some(t) => {
                    let mut gives = vec![("thing".to_string(), Ty::Thing(t as u16))];
                    if let Some(ev) = prelude.traits[t].events.iter().find(|e| e.name == event) {
                        gives.extend(ev.params.iter().cloned());
                    }
                    Some(gives)
                }
                None => declared
                    .iter()
                    .find(|(o, e, _, _)| *o == owner && *e == event)
                    .map(|(_, _, p, _)| p.clone()),
            };
            let Some(gives) = gives else {
                // No such event: said where the handler is, by the mod's check.
                for p in &mut h.params {
                    p.ty = Ty::Error;
                }
                continue;
            };
            let event_name = h.event.clone();
            for (i, p) in h.params.iter_mut().enumerate() {
                let Some((value, ty)) = gives.get(i) else {
                    out.push((
                        file.clone(),
                        crate::diag::common::nothing_for(
                            p.name_range,
                            &event_name,
                            gives.len(),
                            &p.name,
                        ),
                    ));
                    p.ty = Ty::Error;
                    continue;
                };
                // A `Player` where the event gives an `Entity` filters: the handler
                // runs for a player's body, given the player, and the most specific
                // handler runs [T7; P0503]. Client code takes the event's values as
                // they come.
                // A trait's event's value narrows too: what its offerers raise is the
                // trait's to say, and a hearer filters it as it would one of the
                // mod's own [T7; P0503].
                if p.ty.is_narrowed() && ty.is_carrier() && !local_side {
                    p.filter = Some(p.ty);
                    continue;
                }
                p.filter = None;
                if p.ty != Ty::None && p.ty != *ty && !p.ty.is_error() && !ty.is_error() {
                    let narrowing = p.ty.is_narrowed() && ty.is_carrier();
                    let help = narrowing.then(|| format!(
                        "{} takes a `{replicate}` event's values as the event gives them: write `Entity`, and match the value for a player",
                        words.noun("local code")
                    ));
                    // A trait's event's thing is written without its type: the trait
                    // names a value where a struct offers it [stage 39].
                    let help = help.or_else(|| {
                        matches!(ty, Ty::Thing(_))
                            .then(|| format!("write the thing without a type: `{}`", p.name))
                    });
                    // A trait, by its name: "a thing offering `Weighs`", "a value of
                    // `Weighs`".
                    let a = |t: &Ty| match t {
                        Ty::Thing(_) => format!("a thing offering `{}`", type_name(prelude, *t)),
                        Ty::Trait(_) => format!("a value of `{}`", type_name(prelude, *t)),
                        _ => t.a(),
                    };
                    let d = crate::diag::common::value_is_not(
                        p.name_range,
                        &event_name,
                        value,
                        &a(ty),
                        &a(&p.ty),
                    );
                    out.push((
                        file.clone(),
                        match help {
                            Some(h) => d.help(h),
                            None => d,
                        },
                    ));
                    p.ty = Ty::Error;
                    continue;
                }
                p.ty = *ty;
            }
            let params = h.params.clone();
            // An event of a placed thing a setting points at is heard by every
            // entity that has the unit: the handler is told which thing raised
            // it (its lasting id), before the event's values, and runs for its own
            // setting's thing alone ([`SOURCE`]).
            if h.source.is_some() {
                let at = h.event_range;
                h.params.insert(
                    0,
                    HandlerParam {
                        name: SOURCE.to_string(),
                        name_range: at,
                        label: None,
                        ty: Ty::Int,
                        filter: None,
                        with: Vec::new(),
                        with_at: at.end,
                        with_ranges: Vec::new(),
                        default: None,
                        held: None,
                    },
                );
            }
            for f in c.fns.iter_mut().filter(|f| f.of_handler == Some(hi)) {
                if f.timer.is_none() {
                    f.params = params.clone();
                }
            }
        }
        // Two handlers of one of the mod's events that filter alike, now that the
        // event says which `Player` filters (`on died(by: Player)` beside `on
        // died(by)` where `by` is a `Player`): the second would never run.
        for (hi, h) in c.handlers.iter().enumerate() {
            if h.script.is_none() {
                continue;
            }
            if let Some(first) = c.handlers[..hi]
                .iter()
                .find(|x| x.script == h.script && x.filter() == h.filter() && x.action == h.action)
            {
                out.push((
                    file.clone(),
                    Diagnostic::error(
                        "P0403",
                        h.event_range,
                        format!("`{}` already handles `{}`", c.name, h.event),
                    )
                    .label(first.event_range, "handled here first")
                    .help("put both in one handler; the most specific handler runs, so a second one for the same filter would never run"),
                ));
            }
        }
    }
    out
}

/// Which settings point at a placed thing that carries one of the mod's units
/// (`let lever: Button`): only the whole mod knows its units' names. In the
/// mod's code a unit's name wins over one of the engine's types [X1], so
/// `let m: Marker` beside the mod's own `component Marker` is one of those too.
///
/// A dependency's unit counts too (`let hill: Zone` of base-logic's `Zone`), and
/// a unit's name wins over an engine type's there as well: the setting is a
/// placed thing (a `Marker`), whose members are the unit's [K2d; base-lib-4].
pub fn placed_things(prelude: &HostPrelude, units: &mut [UnitSig]) {
    let names: Vec<String> = units
        .iter()
        .filter(|c| c.is_attached())
        .map(|c| c.name.clone())
        .collect();
    let marker = prelude.role_ty(patina_host::roles::TypeRole::Marker);
    for c in units {
        for s in &mut c.settings {
            s.carries = s.named.as_ref().is_some_and(|n| names.contains(&n.0));
            if s.carries
                && let Some(marker) = marker
            {
                s.ty = marker;
            }
        }
    }
}

/// The name an event of the mod's own is raised and waited for under, which its
/// wake's key is a hash of: `<namespace>:<unit in snake case>.<event>`
/// (`game:door.opened`), the namespace the one the mod keys what it declares in
/// [K1]. A backend that wakes paused calls on events names a raise by it.
pub fn raise_name(prelude: &crate::HostPrelude, unit: &str, event: &str) -> String {
    raise_name_in(prelude, &prelude.module, unit, event)
}

/// The name an event of `module`'s unit `unit` is raised under, as that mod keys
/// it: [`raise_name`] in `module`'s namespace (`belts:belt.carried` for `belts`'
/// `Belt`). A wait for a dependency's event listens for it where the host itself
/// wakes a dependent's paused call on the raise
/// ([`crate::limits::ModEventWaits::Raised`]).
pub fn raise_name_in(
    prelude: &crate::HostPrelude,
    module: &str,
    unit: &str,
    event: &str,
) -> String {
    format!("{}:{}.{event}", prelude.key_ns(module), snake(unit))
}

/// A unit's identity between mods and on a generic host's wire: `<mod>::<Unit>`
/// (`bells::Bell`), the mod that declares it named by its id and the unit by its
/// own name in that mod (`Bell` of a held `bells.Bell`). It is one spelling,
/// however code wrote the name: the call ABI's unit id is its hash, an event
/// between mods is named after it ([`mod_event_name`]), and a generic host finds
/// and keeps a unit by it.
pub fn unit_identity(module: &str, unit: &str) -> String {
    let unit = unit.rsplit('.').next().unwrap_or(unit);
    format!("{module}::{unit}")
}

/// The name another mod's event crosses between mods under, as its id and as the
/// key a wait for it listens on: `<mod>::<Unit>.<event>` (`belts::Belt.carried`),
/// the unit by its identity ([`unit_identity`]). The raising mod and every mod that
/// hears or waits for the event name it alike, from the dependency's interface
/// alone.
pub fn mod_event_name(module: &str, unit: &str, event: &str) -> String {
    format!("{}.{event}", unit_identity(module, unit))
}

/// The name a host event of the profile's `surface.events` is waited for under:
/// `host:<event>` (`host:knock`). It can be no raise's name, which has a `.`
/// after its namespace's `:` and a unit.
pub fn host_event_name(event: &str) -> String {
    format!("host:{event}")
}

/// `CoinPurse` to `coin_purse`, as part keys spell a unit.
/// A dependency's unit held under its mod's name (`beltworks.Conveyor`, X1)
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

/// The hidden var that keeps a waiting timer's task: `task#` and a hash of the
/// timer's name, which no var a script writes can be called (T5).
pub fn timer_task_var(timer: &str) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for b in timer.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    format!("task#{h:08x}")
}

/// The function a waiting timer's code is: `<timer>#body`.
pub fn timer_body_name(timer: &str) -> String {
    format!("{timer}#body")
}

/// A timer whose code waits (T5; dec:134-137, 806-808): its code becomes a function
/// of its own, `<timer>#body`, that the timer's run starts as a task owned by the
/// unit and keeps in a hidden var, `task#…`. While that var holds a task the
/// timer's runs skip; the task system lets it go when the task ends, however it
/// ends. The timer's run itself waits for nothing. Run after [`crate::waits::settle`].
pub fn waiting_timers(units: &mut [UnitSig]) {
    for c in units.iter_mut() {
        if c.is(KindClass::PerHandle) {
            continue;
        }
        let mut added = Vec::new();
        for (fi, f) in c.fns.iter().enumerate() {
            let Some(hi) = f.timer else { continue };
            if !(f.waits || f.wait_at.is_some()) {
                continue;
            }
            let h = &c.handlers[hi];
            let qualified = timer_body_name(&h.qualified);
            added.push((
                fi,
                FnSig {
                    marks: Vec::new(),
                    name: qualified
                        .strip_prefix(&format!("{}.", c.name))
                        .unwrap_or(&qualified)
                        .to_string(),
                    qualified,
                    waits: true,
                    waits_itself: f.wait_at.is_some(),
                    timer: None,
                    ..f.clone()
                },
                VarSig {
                    name: timer_task_var(&h.qualified),
                    // No text names it: a hover or a rename never finds it.
                    name_range: TextRange::new(h.event_range.start, h.event_range.start),
                    ty: Ty::opt(Ty::Task),
                    audience: Audience::Authority,
                    init: Const::None,
                    was: Vec::new(),
                    public: false,
                    held: None,
                    persist: false,
                },
            ));
        }
        for (fi, body, var) in added {
            let run = &mut c.fns[fi];
            run.waits = false;
            run.wait_at = None;
            run.calls = Vec::new();
            c.fns.push(body);
            c.vars.push(var);
        }
    }
}

/// The item tree and signatures of one parsed file.
/// `sum` goes on an enum case's value, which a raise sums (`picked_up(kind: Item,
/// sum amount: int)`), and nowhere else [rung 13, E4].
/// `..` before a parameter's type (`values: ..int`, any number of them) goes on a
/// function of the mod's own units and structs: not on a handler, an event, a
/// request, an enum's case, a trait's function or a host item [C12].
fn rest_outside_fns(node: &SyntaxNode, in_fn: bool, diags: &mut Vec<Diagnostic>) {
    use patina_syntax::SyntaxKind as K;
    for child in node.nodes() {
        if matches!(child.kind, K::TraitItem | K::HostItem) {
            rest_in(child, diags);
            continue;
        }
        if !in_fn
            && let Some(p) = ast::Param::cast(child)
            && let Some(dots) = p.rest()
        {
            diags.push(rest_refused(dots));
        }
        // A function's parameters, and nothing deeper.
        let next = match child.kind {
            K::FnMember => true,
            K::ParamList => in_fn,
            _ => false,
        };
        rest_outside_fns(child, next, diags);
    }
}

/// Every `..` before a parameter's type inside `node` (a trait or a host item).
fn rest_in(node: &SyntaxNode, diags: &mut Vec<Diagnostic>) {
    for child in node.nodes() {
        if let Some(p) = ast::Param::cast(child)
            && let Some(dots) = p.rest()
        {
            diags.push(rest_refused(dots));
        }
        rest_in(child, diags);
    }
}

fn rest_refused(dots: &SyntaxToken) -> Diagnostic {
    Diagnostic::error(
        "P0319",
        dots.range,
        "only a function of the mod's own takes any number of values",
    )
    .help("a handler, an event, a request, an enum's case or a trait's function takes each value by name")
}

/// The host's tick-sum modifier (`sum`) written on a parameter that is no enum
/// case's value, where it reads as the parameter's label (A2).
fn sum_outside_cases(
    node: &SyntaxNode,
    host: Words<'_>,
    in_case: bool,
    diags: &mut Vec<Diagnostic>,
) {
    use patina_syntax::SyntaxKind as K;
    let in_case = in_case || node.kind == K::EnumCase;
    for child in node.nodes() {
        if !in_case
            && let Some(p) = ast::Param::cast(child)
            && let Some(word) =
                crate::surface::case_modifier_label(host.0, p, ModifierClass::TickSum)
        {
            let w = &word.text;
            diags.push(
                Diagnostic::error(
                    "P0496",
                    word.range,
                    format!("`{w}` goes on a value of an enum's case, which equal raises in a tick add up"),
                )
                .help(format!("take `{w}` off; write it in the enum: `picked_up(kind: Item, {w} amount: int)`")),
            );
        }
        sum_outside_cases(child, host, in_case, diags);
    }
}

/// Ask the host's dialect at one step of reading the declaration `item`, read so far
/// as `unit` ([`crate::dialect::Dialect::item`]): whether the core reads on.
fn ask_host<'t>(
    cx: &ItemCx<'_>,
    item: ast::KindItem<'t>,
    unit: &mut UnitSig,
    traits: &mut Vec<&'t SyntaxToken>,
    diags: &mut Vec<Diagnostic>,
    step: ItemStep<'t, '_>,
) -> bool {
    let mut api = ItemApi::new(cx, item, unit, traits, diags);
    cx.dialect.item(&mut api, step)
}

pub fn file_items(file: &str, tree: &SyntaxNode, cx: &ItemCx<'_>) -> FileItems {
    let mut out = FileItems::default();
    let Some(sf) = ast::SourceFile::cast(tree) else {
        return out;
    };
    let words = cx.words();
    // The host's words where each stands, against its surface profile.
    out.diagnostics.extend(crate::surface::check(words.0, tree));
    sum_outside_cases(tree, words, false, &mut out.diagnostics);
    rest_outside_fns(tree, false, &mut out.diagnostics);
    // Types are Capitalized and values lowercase, everywhere a name is declared
    // [C8]: the types and what they hold here, a unit's members below, a
    // body's locals in the checker.
    for e in sf.enums() {
        if let Some(name) = e.name() {
            type_name_check("enum", name, &mut out.diagnostics);
        }
        for c in e.cases() {
            if let Some(name) = c.name() {
                lower_name_check(name, &mut out.diagnostics);
            }
            for p in c.params().filter_map(|p| p.name()) {
                lower_name_check(p, &mut out.diagnostics);
            }
        }
    }
    for st in sf.structs() {
        if let Some(name) = st.name() {
            type_name_check("struct", name, &mut out.diagnostics);
        }
        for f in st.fields().filter_map(|f| f.name()) {
            lower_name_check(f, &mut out.diagnostics);
        }
    }
    for t in sf.traits() {
        if let Some(name) = t.name() {
            type_name_check("trait", name, &mut out.diagnostics);
        }
        for f in t.fns() {
            if let Some(name) = f.name() {
                lower_name_check(name, &mut out.diagnostics);
            }
            for p in f.params().filter_map(|p| p.name()) {
                lower_name_check(p, &mut out.diagnostics);
            }
        }
    }
    for a in words.items(sf, KindClass::Conserved) {
        let Some(name) = a.name() else { continue };
        let word = a.word().map_or("", |w| w.text.as_str());
        type_name_check(word, name, &mut out.diagnostics);
        out.conserved.push(ConservedSig {
            name: name.text.clone(),
            name_range: name.range,
            public: a.is_pub(),
        });
    }
    let runs = kind_runs(sf, words);
    for comp in runs {
        let Some(name) = comp.name else { continue };
        let holder = Holder::Kind(comp.kind);
        // A declaration `for` a type is named for it: `gizmo for Hinge`, a name no
        // type or value can have.
        let sig_name = match &comp.for_type {
            Some((target, _)) => format!("{} for {target}", comp.word),
            None => {
                type_name_check(&comp.word, name, &mut out.diagnostics);
                name.text.clone()
            }
        };
        let side = match comp.local_side {
            Some(_) => SideRole::Local,
            None => words.kind_side(comp.kind),
        };
        let mut sig = UnitSig {
            name: sig_name,
            name_range: name.range,
            file: file.to_string(),
            vars: Vec::new(),
            settings: Vec::new(),
            needs: Vec::new(),
            events: Vec::new(),
            fns: Vec::new(),
            handlers: Vec::new(),
            upgrade: None,
            holder,
            local_side: comp.local_side,
            side,
            offers: Vec::new(),
            unknown_offers: false,
            ext: UnitExt::default(),
            public: comp.public,
            foreign: None,
            internal_fns: Vec::new(),
            for_type: comp.for_type.clone(),
            glue_for: None,
            consts: Vec::new(),
            misnamed: Vec::new(),
        };
        // The host's rules for its kind's head: a definition the declaration joins,
        // the kind's own data, a written trait that is the kind's word.
        let mut traits = comp.traits.clone();
        let head = ItemStep::Head;
        if !ask_host(
            cx,
            comp.item,
            &mut sig,
            &mut traits,
            &mut out.diagnostics,
            head,
        ) {
            continue;
        }
        // What it says it offers [X3]. A trait's events are the offerer's own.
        let qualified = comp.item.traits_qualified();
        for t in traits.iter().copied() {
            let by = (qualified.iter())
                .find(|(_, x)| x.range == t.range)
                .and_then(|(q, _)| *q);
            let found = cx.prelude.trait_written(file, by, &t.text);
            match found.map(usize::from) {
                Some(i) if sig.offers.iter().any(|(have, _)| *have == i as u16) => {
                    out.diagnostics.push(Diagnostic::error(
                        "P0402",
                        t.range,
                        format!("`{}` already offers `{}`", sig.name, t.text),
                    ));
                }
                Some(i) => sig.offers.push((i as u16, t.range)),
                None => {
                    sig.unknown_offers = true;
                    out.diagnostics.push(Diagnostic::error(
                        "P0421",
                        t.range,
                        match cx.prelude.clash(&t.text) {
                            Some((a, b)) => format!(
                                "`{}` is a type of both `{a}` and `{b}`, so this can't say which",
                                t.text
                            ),
                            None => format!("there is no trait `{}`", t.text),
                        },
                    ));
                }
            }
        }
        let members: Vec<Member<'_>> = comp.members;
        // Every member's name first, of every kind: a name belongs to one member, and
        // a parameter checked below sees them all, whichever comes first in the file.
        let mut named: Vec<(String, TextRange)> = Vec::new();
        // The members declared under a name already taken (reported, and left out).
        let mut twice: Vec<usize> = Vec::new();
        for (member_index, member) in members.iter().enumerate() {
            let name = match *member {
                Member::Var(v) => v.name(),
                Member::Setting(s) => s.name(),
                Member::Needs(n) => n.name(),
                Member::Event(e) => e.name(),
                Member::Fn(f) => f.name(),
                Member::Handler(_) | Member::Upgrade(_) => None,
            };
            let Some(name) = name else { continue };
            match named.iter().find(|(n, _)| *n == name.text) {
                Some((_, first)) => {
                    out.diagnostics.push(
                        Diagnostic::error(
                            "P0402",
                            name.range,
                            format!("`{}` already belongs to `{}`", name.text, sig.name),
                        )
                        .label(*first, "declared here first"),
                    );
                    twice.push(member_index);
                }
                None => named.push((name.text.clone(), name.range)),
            }
        }
        for (member_index, member) in members.iter().enumerate() {
            if twice.contains(&member_index) {
                continue;
            }
            // The host's rules for a member of its kind (a block keeps no `var`).
            let step = ItemStep::Member(*member);
            if !ask_host(
                cx,
                comp.item,
                &mut sig,
                &mut Vec::new(),
                &mut out.diagnostics,
                step,
            ) {
                twice.push(member_index);
                continue;
            }
            match *member {
                // A member whose declaration is a mistake (reported) stays declared,
                // of no type, so that each use of it is not one more error.
                Member::Var(v) => {
                    // One the parser couldn't read is said there: of no type, and
                    // the names it may have meant are no new error either.
                    let read = if v.broken() {
                        sig.misnamed.extend(v.meant_names());
                        None
                    } else {
                        var_sig(
                            v,
                            &members,
                            cx,
                            sig.local_side.is_some(),
                            &mut out.diagnostics,
                        )
                    };
                    let broken = match read {
                        Some(var) => {
                            sig.vars.push(var);
                            false
                        }
                        None => {
                            let Some(n) = v.name() else { continue };
                            sig.vars.push(VarSig {
                                name: n.text.clone(),
                                name_range: n.range,
                                ty: Ty::Error,
                                audience: Audience::Authority,
                                init: Const::Int(0),
                                was: Vec::new(),
                                public: false,
                                held: None,
                                persist: false,
                            });
                            true
                        }
                    };
                    let step = ItemStep::Var {
                        member: v,
                        index: sig.vars.len() - 1,
                        broken,
                    };
                    ask_host(
                        cx,
                        comp.item,
                        &mut sig,
                        &mut Vec::new(),
                        &mut out.diagnostics,
                        step,
                    );
                }
                Member::Setting(s) => {
                    // As a var's, above.
                    let read = if s.broken() {
                        sig.misnamed.extend(s.meant_names());
                        None
                    } else {
                        setting_sig(s, cx, &mut out.diagnostics)
                    };
                    match read {
                        Some(set) => sig.settings.push(set),
                        None => sig.settings.extend(s.name().map(|n| SettingSig {
                            name: n.text.clone(),
                            name_range: n.range,
                            ty: Ty::Error,
                            init: Const::Int(0),
                            init_range: n.range,
                            init_text: String::new(),
                            plain_number: false,
                            tooltip: None,
                            with: Vec::new(),
                            named: None,
                            carries: false,
                            range: None,
                            public: s.is_pub(),
                            placed: false,
                            was: s.was().iter().map(|t| t.text.clone()).collect(),
                        })),
                    }
                }
                Member::Needs(n) => {
                    if let Some(t) = n.ty()
                        && !mod_known(cx.prelude, t, &mut out.diagnostics)
                    {
                        continue;
                    }
                    if let (Some(nm), Some(ty)) = (n.name(), n.ty().and_then(|t| t.name())) {
                        lower_name_check(nm, &mut out.diagnostics);
                        mod_name_check(cx.prelude, nm, &mut out.diagnostics);
                        sig.needs.push(NeedSig {
                            name: nm.text.clone(),
                            name_range: nm.range,
                            unit: cx.prelude.unit_name(
                                cx.file,
                                n.ty().and_then(|t| t.qualifier()).map(|q| q.text.as_str()),
                                &ty.text,
                            ),
                            unit_range: ty.range,
                        });
                    }
                }
                Member::Event(e) => {
                    if let Some(nm) = e.name() {
                        lower_name_check(nm, &mut out.diagnostics);
                        mod_name_check(cx.prelude, nm, &mut out.diagnostics);
                        let mut params = Vec::new();
                        for p in e.params() {
                            let Some(pn) = p.name() else { continue };
                            lower_name_check(pn, &mut out.diagnostics);
                            let ty = match p.ty() {
                                Some(t) => cx.type_ref(t, &mut out.diagnostics),
                                None => {
                                    out.diagnostics.push(
                                        Diagnostic::error(
                                            "P0411",
                                            pn.range,
                                            format!("`{}` needs a type", pn.text),
                                        )
                                        .help(format!(
                                            "write the type of value it carries after a colon, such as `{}: int`",
                                            pn.text
                                        )),
                                    );
                                    None
                                }
                            };
                            let ty = ty.unwrap_or(Ty::Error);
                            // What an event carries is sent as a call's values are.
                            if !cx.prelude.carries(ty) || ty == Ty::Unit {
                                out.diagnostics.push(
                                    Diagnostic::error(
                                        "P0511",
                                        p.ty().map_or(pn.range, |t| t.range()),
                                        format!("an event can't carry {}", a_type(cx.prelude, ty)),
                                    )
                                    .help(crate::prelude::event_carries(cx.prelude.words())),
                                );
                            }
                            // A raise sums one value at most: one carried value
                            // may be an enum with a case that sums [rung 13, E4].
                            if cx.prelude.sums(ty)
                                && let Some((first, _)) =
                                    params.iter().find(|(_, t)| cx.prelude.sums(*t))
                            {
                                out.diagnostics.push(
                                    Diagnostic::error(
                                        "P0497",
                                        pn.range,
                                        format!(
                                            "`{}` carries `{first}` already, whose cases sum a value: a raise sums one",
                                            nm.text
                                        ),
                                    )
                                    .help("carry one value whose cases say `sum`"),
                                );
                            }
                            params.push((pn.text.clone(), ty));
                        }
                        let replicate = cx
                            .words()
                            .modifier_word(ModifierClass::Replicate, "replicated");
                        let synced = cx.words().replicate(e.modifiers()).map(|s| match s.audience.as_deref() {
                            None => Audience::Public,
                            Some("owner") => Audience::Owner,
                            Some(other) => {
                                out.diagnostics.push(
                                    Diagnostic::error(
                                        "P0406",
                                        s.range,
                                        format!("`{replicate}({other})` isn't supported for an event by this compiler yet"),
                                    )
                                    .help(format!("use `{replicate}` (everyone who can see it) or `{replicate}(owner)`")),
                                );
                                Audience::Public
                            }
                        });
                        if let (Some(_), Some(s)) = (synced, cx.words().replicate(e.modifiers())) {
                            // A per-handle kind's events (Manifold's block's) have no
                            // entity to reach another machine on.
                            if sig.is(KindClass::PerHandle) {
                                let words = cx.words();
                                let a = crate::surface::a(
                                    sig.kind().and_then(|k| k.word(words.0)).unwrap_or("kind"),
                                );
                                out.diagnostics.push(Diagnostic::error(
                                    "P0406",
                                    s.range,
                                    format!(
                                        "{a}'s events stay on {}: {a} has no {} {} know",
                                        words.noun("authority"),
                                        words.noun("carrier"),
                                        words.noun("local machines")
                                    ),
                                ));
                            }
                            // Players' machines know the values, not this world's
                            // entities or its players' bodies [C9].
                            for (pn, ty) in &params {
                                if !synced_value_ok(*ty) {
                                    out.diagnostics.push(
                                        Diagnostic::error(
                                            "P0406",
                                            nm.range,
                                            format!(
                                                "a `{replicate}` event carries values {} can read: `{pn}` is {}",
                                                cx.words().noun("local machines"),
                                                a_type(cx.prelude, *ty)
                                            ),
                                        )
                                        .help(format!("carry numbers, text, enum cases or places; keep the rest in a `{replicate} var`")),
                                    );
                                }
                            }
                        }
                        sig.events.push(EventDecl {
                            name: nm.text.clone(),
                            name_range: nm.range,
                            public: e.is_pub(),
                            params,
                            synced,
                        });
                    }
                }
                Member::Fn(_) | Member::Handler(_) | Member::Upgrade(_) => {}
            }
        }
        // The events its traits promise are its own to raise, with the values the
        // trait says they carry [X3; trait events, 2026-12-04]. One the unit
        // declares itself is that event, and carries the same values.
        for &(t, at) in &sig.offers {
            let tr = &cx.prelude.traits[t as usize];
            for ev in &tr.events {
                match sig.events.iter().find(|e| e.name == ev.name) {
                    None => sig.events.push(EventDecl {
                        name: ev.name.clone(),
                        name_range: at,
                        public: tr.public || cx.prelude.is_foreign(&tr.name),
                        params: ev.params.clone(),
                        synced: None,
                    }),
                    Some(own) => {
                        let types =
                            |p: &[(String, Ty)]| p.iter().map(|(_, t)| *t).collect::<Vec<_>>();
                        if types(&own.params) != types(&ev.params)
                            && !own
                                .params
                                .iter()
                                .chain(&ev.params)
                                .any(|(_, t)| t.is_error())
                        {
                            out.diagnostics.push(
                                Diagnostic::error(
                                    "P0511",
                                    own.name_range,
                                    format!(
                                        "`{}` is `{}`'s event, which carries ({}): it can't carry other values here",
                                        ev.name,
                                        tr.name,
                                        ev.params
                                            .iter()
                                            .map(|(n, t)| format!("{n}: {}", a_type(cx.prelude, *t)))
                                            .collect::<Vec<_>>()
                                            .join(", ")
                                    ),
                                )
                                .help(format!(
                                    "declare it as `{}` does, or leave it out: offering `{}` declares it",
                                    tr.name, tr.name
                                )),
                            );
                        }
                    }
                }
            }
        }
        for (member_index, member) in members.iter().enumerate() {
            if twice.contains(&member_index) {
                continue;
            }
            match *member {
                Member::Fn(f) => {
                    if let Some(fs) =
                        fn_sig(&sig, &named, f, member_index, cx, &mut out.diagnostics)
                    {
                        sig.fns.push(fs);
                    }
                }
                Member::Handler(h) => {
                    if let Some(mut hs) = handler_sig(
                        &mut sig,
                        &named,
                        comp.item,
                        h,
                        member_index,
                        cx,
                        &mut out.diagnostics,
                    ) {
                        // A timer [T5]: its code is a function of its own, which
                        // the engine's timer for it runs (the engine keeps when).
                        // It is named by the interval as written (and which one,
                        // when two are written alike): an edit to that text makes
                        // a new timer, and an edit to its code alone does not.
                        if let Some(text) = hs.every.clone() {
                            let alike = sig
                                .handlers
                                .iter()
                                .filter(|x| x.every.as_deref() == Some(text.as_str()))
                                .count();
                            if alike > 0 {
                                hs.qualified = format!("{}#{}", hs.qualified, alike + 1);
                            }
                            let calls = h
                                .body()
                                .map(|b| crate::waits::body_calls(b.syntax()).1)
                                .unwrap_or_default();
                            sig.fns.push(FnSig {
                                marks: Vec::new(),
                                name: format!("{}#run", hs.event),
                                name_range: hs.event_range,
                                public: false,
                                internal: false,
                                params: Vec::new(),
                                ret: Ty::Unit,
                                fails: None,
                                mints: None,
                                qualified: format!("{}#run", hs.qualified),
                                member_index,
                                waits: false,
                                waits_itself: false,
                                calls,
                                of_handler: Some(sig.handlers.len()),
                                ret_range: hs.event_range,
                                // Where the timer's code waits itself, if it does:
                                // [`waiting_timers`] makes that code a task of its
                                // own (T5).
                                wait_at: if sig.is(KindClass::PerHandle) {
                                    None
                                } else {
                                    h.body().and_then(|b| first_wait(b.syntax()))
                                },
                                acts: false,
                                default_of: None,
                                timer: Some(sig.handlers.len()),
                                getter: None,
                                held: None,
                                rest: false,
                            });
                            sig.handlers.push(hs);
                            continue;
                        }
                        if let Some(first) = sig.handlers.iter().find(|x| {
                            x.event == hs.event
                                && x.filter() == hs.filter()
                                && x.action == hs.action
                        }) {
                            out.diagnostics.push(
                                Diagnostic::error(
                                    "P0403",
                                    hs.event_range,
                                    format!("`{}` already handles `{}`", sig.name, hs.event),
                                )
                                .label(first.event_range, "handled here first")
                                .help("put both in one handler; the most specific handler runs, so a second one for the same filter would never run"),
                            );
                            continue;
                        }
                        // A handler whose code waits runs as a task its event starts:
                        // its body is a function of its own, which waits like any
                        // other [M2; decided under the owner's delegation, 2026-11-11].
                        // Editor code never waits (P0951): its handlers run at once.
                        if hs.rollback.is_none()
                            && !sig.on_editor()
                            && let Some(body) = h.body()
                        {
                            let (waits_itself, calls) = crate::waits::body_calls(body.syntax());
                            if waits_itself || !calls.is_empty() {
                                sig.fns.push(FnSig {
                                    marks: Vec::new(),
                                    name: format!("{}#wait", hs.event),
                                    name_range: hs.event_range,
                                    public: false,
                                    internal: false,
                                    params: hs.params.clone(),
                                    ret: Ty::Unit,
                                    fails: None,
                                    mints: None,
                                    qualified: format!("{}#wait", hs.qualified),
                                    member_index,
                                    waits: waits_itself,
                                    waits_itself,
                                    calls,
                                    of_handler: Some(sig.handlers.len()),
                                    ret_range: hs.event_range,
                                    wait_at: first_wait(body.syntax()),
                                    acts: false,
                                    default_of: None,
                                    timer: None,
                                    getter: None,
                                    held: None,
                                    rest: false,
                                });
                            }
                        }
                        sig.handlers.push(hs);
                    }
                }
                Member::Upgrade(u) => {
                    let keyword_range = u.keyword().map_or(u.range(), |k| k.range);
                    if let Some(first) = &mut sig.upgrade {
                        first.again = true;
                        out.diagnostics.push(
                            Diagnostic::error(
                                "P0960",
                                keyword_range,
                                format!("`{}` already has an upgrade", sig.name),
                            )
                            .label(first.keyword_range, "the first is here")
                            .help("put everything an older copy needs into one `upgrade`"),
                        );
                        continue;
                    }
                    let (old, old_range) =
                        u.old().map_or(("old".to_string(), keyword_range), |t| {
                            (t.text.clone(), t.range)
                        });
                    sig.upgrade = Some(UpgradeSig {
                        old,
                        old_range,
                        keyword_range,
                        member_index,
                        old_fields: Vec::new(),
                        old_unread: Vec::new(),
                        reads: Vec::new(),
                        again: false,
                    });
                }
                _ => {}
            }
        }
        // Old names [O5]: a var's or a setting's old name is free, and given once
        // [A1; the owner's decision, 2026-12-05].
        let mut olds: Vec<(String, TextRange)> = Vec::new();
        for was in members.iter().filter_map(|m| match m {
            Member::Var(v) => Some(v.was()),
            Member::Setting(s) => Some(s.was()),
            _ => None,
        }) {
            for t in was {
                if let Some(r) = sig.member_range(&t.text) {
                    out.diagnostics.push(
                        Diagnostic::error(
                            "P0961",
                            t.range,
                            format!("`{}` is still a member of `{}`, so it can't be an old name", t.text, sig.name),
                        )
                        .label(r, "declared here")
                        .help("`was` names what a var or a setting was called before; a member of that name now would take its saved value"),
                    );
                } else if let Some((_, first)) = olds.iter().find(|(n, _)| *n == t.text) {
                    out.diagnostics.push(
                        Diagnostic::error(
                            "P0962",
                            t.range,
                            format!("`{}` is already an old name of another member", t.text),
                        )
                        .label(*first, "here"),
                    );
                } else {
                    olds.push((t.text.clone(), t.range));
                }
            }
        }
        // A filtered handler beside an unfiltered one for the same event is named by
        // its filter, so both have their own identity.
        let events: Vec<String> = sig.handlers.iter().map(|h| h.event.clone()).collect();
        for h in &mut sig.handlers {
            if events.iter().filter(|e| **e == h.event).count() > 1
                && let Some(f) = h.filter()
            {
                h.qualified = format!("{}.{}({f})", sig.name, h.event);
            }
        }
        // The function a waiting handler's code became is named after its handler, by
        // the name the handler ends with: two handlers of one event that both wait
        // (one for players, one for anything) are two functions [W12c].
        for i in 0..sig.fns.len() {
            if let Some(h) = sig.fns[i].of_handler.and_then(|hi| sig.handlers.get(hi)) {
                // (A timer's does not wait: it is what its timer runs.)
                let how = if sig.fns[i].timer.is_some() {
                    "run"
                } else {
                    "wait"
                };
                let qualified = format!("{}#{how}", h.qualified);
                sig.fns[i].name = qualified
                    .strip_prefix(&format!("{}.", sig.name))
                    .unwrap_or(&qualified)
                    .to_string();
                sig.fns[i].qualified = qualified;
            }
        }
        // A handler's code is the module's function `<Component>.<event>`, and so is
        // a function of that name: one name for two bodies, of which the module kept
        // one [BK1]. Until every handler has a name no function can have, a
        // function is not named like an event its unit handles.
        for f in sig.fns.iter().filter(|f| f.of_handler.is_none()) {
            if let Some(h) = sig.handlers.iter().find(|h| h.event == f.name) {
                out.diagnostics.push(
                    Diagnostic::error(
                        "P0416",
                        f.name_range,
                        format!(
                            "`{}` is the event `{}` handles, so it can't also be a function's name",
                            f.name, sig.name
                        ),
                    )
                    .label(h.event_range, "handled here")
                    .help(format!(
                        "rename the function: the handler's code and the function would be one name to the {}",
                        cx.words().noun("host")
                    )),
                );
            }
        }
        // A predicted handler runs on the presser's machine when its unit is
        // there, and a unit is there by what that machine has of it: a synced
        // var or a setting [P2]. With neither, the handler could never run there.
        let words = cx.words();
        if !sig.vars.iter().any(|v| v.audience != Audience::Authority)
            && sig.settings.is_empty()
            && let Some(at) = sig.handlers.iter().find_map(|h| h.rollback)
        {
            out.diagnostics.push(
                Diagnostic::error(
                    "P0844",
                    at,
                    format!(
                        "`{}` has a {} handler, but nothing {} has: it would never run there",
                        sig.name,
                        words.modifier_word(ModifierClass::Rollback, "rollback"),
                        words.noun("local machine")
                    ),
                )
                .help(format!(
                    "give the {} a `{}` var or a setting: a plain `var` exists only on {}",
                    words.noun("holder"),
                    words.modifier_word(ModifierClass::Replicate, "replicated"),
                    words.noun("authority")
                )),
            );
        }
        // The host's rules over the whole unit, its members read.
        let done = ItemStep::Done;
        ask_host(
            cx,
            comp.item,
            &mut sig,
            &mut Vec::new(),
            &mut out.diagnostics,
            done,
        );
        if let Some(first) = out.units.iter().find(|c| c.name == sig.name) {
            out.diagnostics.push(
                Diagnostic::error(
                    "P0404",
                    sig.name_range,
                    format!("`{}` is declared twice", sig.name),
                )
                .label(first.name_range, "first declared here"),
            );
            continue;
        }
        out.units.push(sig);
    }
    // Structs' and extended types' functions: each holder's functions take its
    // value as `self` [A4].
    let holders = sf
        .structs()
        .filter_map(|s| {
            let name = s.name()?;
            // The struct this declaration made: a second declaration of its name,
            // or one named like a type of the host's, made none (reported there).
            let declared = cx.prelude.strukt(&name.text)?;
            if declared.file != file || declared.name_range != name.range {
                return None;
            }
            let ty = declared.ty;
            Some((name, Holder::Struct(ty), s.members().collect::<Vec<_>>()))
        })
        .collect::<Vec<_>>();
    // What `extend` adds to a type: every block of one type in the file is one
    // holder, its functions in the order written (so `extend Motions` may be
    // written as often as reads well).
    let mut holders: Vec<(&SyntaxToken, Holder, Vec<Member<'_>>, Option<Glue>)> = holders
        .into_iter()
        .map(|(n, h, m)| (n, h, m, None))
        .collect();
    for e in sf.extends() {
        let path = e.path();
        let Some(name) = path.last().copied() else {
            continue;
        };
        let holder = match cx.prelude.extended_type(file, &path).map(|(_, ty)| ty) {
            Some(ty @ (Ty::Host(_) | Ty::Struct(_))) => Holder::Extend(ty),
            // No type: a dependency's unit, which a glue mod extends, found for
            // the whole mod by [`glue_targets`] [X3; crossmod-1 G]. Every block that
            // names one unit is one holder.
            None => {
                let module = (path.len() > 1).then(|| path[0].text.clone());
                let traits: Vec<(String, TextRange)> = e
                    .traits()
                    .iter()
                    .map(|t| (t.text.clone(), t.range))
                    .collect();
                match holders.iter_mut().find(|(n, _, _, g)| {
                    n.text == name.text && g.as_ref().is_some_and(|g| g.module == module)
                }) {
                    Some((_, _, members, Some(g))) => {
                        members.extend(e.members());
                        g.traits.extend(traits);
                    }
                    _ => holders.push((
                        name,
                        Holder::Extend(Ty::Error),
                        e.members().collect(),
                        Some(Glue {
                            name: name.text.clone(),
                            at: name.range,
                            module,
                            traits,
                            handle_key: None,
                        }),
                    )),
                }
                continue;
            }
            Some(_) => {
                out.diagnostics.push(Diagnostic::error(
                    "P0424",
                    name.range,
                    format!("there is no type `{}` to extend here", name.text),
                ));
                continue;
            }
        };
        // `extend T: Trait`: a type offers its traits where it is declared. Only a glue
        // mod's `extend dep.Component: Trait` offers one for another mod's type [X3].
        if let Some(first) = e.traits().first() {
            out.diagnostics.push(
                Diagnostic::error(
                    "P0447",
                    first.range,
                    format!(
                        "`{}` offers its traits where it is declared: `extend` here adds functions only",
                        name.text
                    ),
                )
                .help(format!(
                    "a glue mod offers a trait for a dependency's {}: `extend beltworks.Conveyor: Freezable {{ … }}`",
                    cx.prelude.words().noun("holder")
                )),
            );
        }
        match holders.iter_mut().find(|(_, h, _, _)| *h == holder) {
            Some((_, _, members, _)) => members.extend(e.members()),
            None => holders.push((name, holder, e.members().collect::<Vec<_>>(), None)),
        }
    }
    for (name, holder, members, glue) in holders {
        // A type's functions are held under the name the mod holds the type under, so
        // two mods' types of one name have a holder each [X1].
        let held = match (holder, &glue) {
            (Holder::Extend(_), None) => (sf.extends())
                .find(|e| e.path().last().is_some_and(|n| n.range == name.range))
                .and_then(|e| {
                    cx.prelude
                        .extended_type(file, &e.path())
                        .map(|(n, _)| n.to_string())
                }),
            _ => None,
        };
        let mut sig = UnitSig {
            name: held.unwrap_or_else(|| name.text.clone()),
            name_range: name.range,
            file: file.to_string(),
            vars: Vec::new(),
            settings: Vec::new(),
            needs: Vec::new(),
            events: Vec::new(),
            fns: Vec::new(),
            handlers: Vec::new(),
            upgrade: None,
            holder,
            local_side: None,
            side: SideRole::Authority,
            offers: Vec::new(),
            unknown_offers: false,
            ext: UnitExt::default(),
            public: false,
            foreign: None,
            internal_fns: Vec::new(),
            for_type: None,
            glue_for: None,
            consts: Vec::new(),
            misnamed: Vec::new(),
        };
        let me = holder.self_ty().unwrap_or(Ty::Error);
        let mut named: Vec<(String, TextRange)> = members
            .iter()
            .filter_map(|m| match m {
                Member::Fn(f) => f.name().map(|n| (n.text.clone(), n.range)),
                _ => None,
            })
            .collect();
        // A struct's functions read its fields by their bare names: a parameter
        // can't take one [C7].
        if let Some(Ty::Struct(s)) = holder.self_ty() {
            named.extend(s.fields.iter().map(|(f, _)| (f.clone(), name.range)));
        }
        for (member_index, member) in members.iter().enumerate() {
            let Member::Fn(f) = *member else { continue };
            // A dependency's surface writes an `extend`'s functions as signatures
            // [K2c; base-lib-4].
            if f.body().is_none()
                && f.arrow_value().is_none()
                && !crate::interface::Interface::is_surface(file)
            {
                if let Some(n) = f.name() {
                    out.diagnostics.push(Diagnostic::error(
                        "P0422",
                        n.range,
                        format!("`{}` needs a body here: write it with `{{ … }}`", n.text),
                    ));
                }
                continue;
            }
            if let Some(mut fs) = fn_sig(&sig, &named, f, member_index, cx, &mut out.diagnostics) {
                // Only a unit's function pauses (the checker refuses a wait
                // here): nothing downstream meets a holder's function that waits.
                fs.waits = false;
                fs.waits_itself = false;
                fs.params.insert(
                    0,
                    HandlerParam {
                        name: "self".into(),
                        name_range: fs.name_range,
                        label: None,
                        ty: me,
                        filter: None,
                        with: Vec::new(),
                        with_at: fs.name_range.end,
                        with_ranges: Vec::new(),
                        default: None,
                        held: None,
                    },
                );
                if let Some(first) = sig.fns.iter().find(|x| x.name == fs.name) {
                    out.diagnostics.push(
                        Diagnostic::error(
                            "P0402",
                            fs.name_range,
                            format!("`{}` already belongs to `{}`", fs.name, sig.name),
                        )
                        .label(first.name_range, "declared here first"),
                    );
                    continue;
                }
                sig.fns.push(fs);
            }
        }
        sig.glue_for = glue;
        out.units.push(sig);
    }
    if let Some(free) = top_level(file, sf, cx, &mut out.diagnostics) {
        out.units.push(free);
    }
    // Error nodes at the item level were reported by the parser.
    let _ = SyntaxKind::Error;
    for c in &mut out.units {
        held_names(cx.prelude, file, c);
    }
    out
}

/// The units a unit's signature names (what its `with`s ask, what its
/// settings point at), as the mod holds them: a dependency's this file imports
/// under another name is named by the mod's name for it [X1].
fn held_names(prelude: &HostPrelude, file: &str, c: &mut UnitSig) {
    if prelude.imports.iter().all(|i| i.file != file) {
        return;
    }
    let held = |w: &mut String| *w = prelude.unit_name(file, None, w);
    let params = c
        .handlers
        .iter_mut()
        .flat_map(|h| h.params.iter_mut())
        .chain(c.fns.iter_mut().flat_map(|f| f.params.iter_mut()));
    for p in params {
        p.with.iter_mut().for_each(held);
    }
    for s in &mut c.settings {
        for (w, _) in &mut s.with {
            held(w);
        }
        if let Some((n, _)) = &mut s.named {
            held(n);
        }
    }
}

/// A top-level function or constant [D4] whose name another file of the mod
/// declares at its top too: any code reads them by their bare names, so each is
/// the mod's one. Said where the later file declares it.
fn top_level_clashes(units: &[UnitSig]) -> Vec<(String, Diagnostic)> {
    let mut seen: Vec<(&str, &str)> = Vec::new();
    let mut out = Vec::new();
    for c in units.iter().filter(|c| c.is_free()) {
        let names = c
            .fns
            .iter()
            .map(|f| (f.name.as_str(), f.name_range))
            .chain(c.consts.iter().map(|s| (s.name.as_str(), s.name_range)));
        for (name, at) in names {
            match seen.iter().find(|(n, file)| *n == name && *file != c.file) {
                Some((_, file)) => out.push((
                    c.file.clone(),
                    Diagnostic::error(
                        "P0420",
                        at,
                        format!("`{name}` is declared at the top of `{file}` already"),
                    )
                    .help("the mod's code names it alone, so it is declared once: rename one"),
                )),
                None => seen.push((name, &c.file)),
            }
        }
    }
    out
}

/// The prelude's free functions, called by their bare names in any code: a
/// top-level function may not take one's name [D4].
pub const FREE_NAMES: &[&str] = &[
    "max",
    "min",
    "random",
    "now",
    "random_offset",
    "after",
    "print",
    "round",
    "floor",
    "ceil",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "atan2",
    "exp",
    "ln",
    "pow",
    "sqrt",
];

/// Those of [`FREE_NAMES`] that work out a value from what they are given and nothing else.
pub const COMPUTES: &[&str] = &[
    "max", "min", "round", "floor", "ceil", "sin", "cos", "tan", "asin", "acos", "atan", "atan2",
    "exp", "ln", "pow", "sqrt",
];

/// The functions and constants written at the top of file `file`, as one holder
/// [D4], or `None` when it has neither. A function takes no `self` and runs on no
/// entity; a constant is a value written out, as a setting's default is.
fn top_level(
    file: &str,
    sf: ast::SourceFile<'_>,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<UnitSig> {
    let fns: Vec<ast::FnMember<'_>> = sf.top_fns().collect();
    let lets: Vec<ast::SettingMember<'_>> = sf.top_lets().collect();
    let first = fns
        .first()
        .and_then(|f| f.name())
        .or_else(|| lets.first().and_then(|l| l.name()))?;
    let mut sig = UnitSig {
        // A name no type or value can have, as a gizmo's.
        name: format!("top of {file}"),
        name_range: first.range,
        file: file.to_string(),
        vars: Vec::new(),
        settings: Vec::new(),
        needs: Vec::new(),
        events: Vec::new(),
        fns: Vec::new(),
        handlers: Vec::new(),
        upgrade: None,
        holder: Holder::Free,
        local_side: None,
        side: SideRole::Authority,
        offers: Vec::new(),
        unknown_offers: false,
        ext: UnitExt::default(),
        public: false,
        foreign: None,
        internal_fns: Vec::new(),
        for_type: None,
        glue_for: None,
        consts: Vec::new(),
        misnamed: Vec::new(),
    };
    let reserved = |name: &SyntaxToken, diags: &mut Vec<Diagnostic>| {
        if FREE_NAMES.contains(&name.text.as_str()) {
            diags.push(
                Diagnostic::error(
                    "P0420",
                    name.range,
                    format!("`{}` is the language's own function", name.text),
                )
                .help("give it a name of its own"),
            );
            return true;
        }
        false
    };
    for l in &lets {
        let Some(name) = l.name() else { continue };
        if reserved(name, diags) {
            continue;
        }
        // Not offered to other mods yet, as a top-level function isn't [D4].
        if l.is_pub() || l.internal().is_some() {
            diags.push(
                Diagnostic::error(
                    "P0419",
                    name.range,
                    format!(
                        "`{}` is written at the top of a file: it is its own mod's, and isn't offered to others yet",
                        name.text
                    ),
                )
                .help(format!(
                    "leave out `pub` and `internal`; another mod reads the settings of {}",
                    crate::surface::a(&format!("`pub` {}", cx.prelude.words().noun("holder")))
                )),
            );
            continue;
        }
        // A value that isn't written out is this place's mistake: a constant at the
        // top of a file is a value written out (P0419), not a setting's default.
        let mut said = Vec::new();
        let s = setting_sig(*l, cx, &mut said);
        diags.extend(said.into_iter().map(|d| match d.code {
            "P0409" => Diagnostic::error(
                "P0419",
                d.range,
                format!(
                    "`{}` is a constant at the top of a file, and its value must be written out: a number with its unit, a word, a yes or no, an asset or an enum case",
                    name.text
                ),
            )
            .help("work the value out where it is read, or write it out here"),
            _ => d,
        }));
        let Some(s) = s else {
            continue;
        };
        if s.named.is_some()
            || s.range.is_some()
            || matches!(
                s.init,
                Const::Part(_) | Const::None | Const::Empty | Const::List(_) | Const::Struct(_)
            )
        {
            diags.push(
                Diagnostic::error(
                    "P0419",
                    s.name_range,
                    format!(
                        "`{}` is a constant: a number, a time, a word, a yes or no, an asset or a case, written out",
                        s.name
                    ),
                )
                .help(format!(
                    "a list, a range or a placed thing is the setting of {}: write the `let` inside it",
                    crate::surface::a(cx.prelude.words().noun("holder"))
                )),
            );
            continue;
        }
        if let Some(prev) = sig.consts.iter().find(|c| c.name == s.name) {
            diags.push(
                Diagnostic::error(
                    "P0420",
                    s.name_range,
                    format!("`{}` is declared twice at the top of this file", s.name),
                )
                .label(prev.name_range, "declared here first"),
            );
            continue;
        }
        sig.consts.push(s);
    }
    // A parameter may share a top-level function's name: it is a value, called
    // by no one.
    let named: Vec<(String, TextRange)> = Vec::new();
    for (member_index, f) in fns.iter().enumerate() {
        let Some(name) = f.name() else { continue };
        if reserved(name, diags) {
            continue;
        }
        if f.body().is_none() && f.arrow_value().is_none() {
            diags.push(Diagnostic::error(
                "P0422",
                name.range,
                format!("`{}` needs a body here: write it with `{{ … }}`", name.text),
            ));
            continue;
        }
        let Some(mut fs) = fn_sig(&sig, &named, *f, member_index, cx, diags) else {
            continue;
        };
        if fs.public || fs.internal {
            diags.push(
                Diagnostic::error(
                    "P0419",
                    fs.name_range,
                    format!(
                        "`{}` is written at the top of a file: it is its own mod's, and isn't offered to others yet",
                        fs.name
                    ),
                )
                .help(format!(
                    "leave out `pub`; another mod calls the functions of {}",
                    crate::surface::a(&format!("`pub` {}", cx.prelude.words().noun("holder")))
                )),
            );
        }
        // It only computes: the checker refuses a wait in it.
        fs.waits = false;
        fs.waits_itself = false;
        if let Some(prev) = sig
            .fns
            .iter()
            .map(|x| (&x.name, x.name_range))
            .chain(sig.consts.iter().map(|c| (&c.name, c.name_range)))
            .find(|(n, _)| **n == fs.name)
        {
            diags.push(
                Diagnostic::error(
                    "P0420",
                    fs.name_range,
                    format!("`{}` is declared twice at the top of this file", fs.name),
                )
                .label(prev.1, "declared here first"),
            );
            continue;
        }
        sig.fns.push(fs);
    }
    Some(sig)
}

/// Each glue mod's `extend dep.Component: Trait { … }` [X3; crossmod-1 G]: the
/// dependency's `pub` unit it names, which its functions' `self` is (its `pub`
/// functions and vars, through the host, as a needed one's are), and the traits it
/// offers for that unit's type. Or a dependency's `pub block`, whose blocks its
/// functions run on, `self` the block as a search finds it (its type and its
/// `.position`) [the owner's decision, 2026-12-05]. A name no dependency gives a
/// `pub` unit or block is P0424, and the mod's own unit or block type
/// offers its traits where it is declared. A trait the mod already offers for that
/// unit, in this `extend` or another of any file, is P0402, as on a type of its own.
pub fn glue_targets(prelude: &HostPrelude, units: &mut [UnitSig]) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    // What the mod offers so far: the dependency's unit, and the trait.
    let mut offered: Vec<(usize, u16)> = Vec::new();
    for gi in 0..units.len() {
        let Some(glue) = units[gi].glue_for.clone() else {
            continue;
        };
        let file = units[gi].file.clone();
        // A dependency's id may hold `-`, which a name writes `_`.
        let of_module = |c: &UnitSig| {
            glue.module.as_ref().is_none_or(|m| {
                c.foreign
                    .as_ref()
                    .is_some_and(|f| f == m || f.replace('-', "_") == *m)
            })
        };
        let found = units.iter().position(|c| {
            c.is_attached() && c.foreign.is_some() && c.local_name() == glue.name && of_module(c)
        });
        // Or a dependency's `pub block`: its functions run on one of the type's
        // blocks, `self`, found as a search finds it [X3; the owner's decision,
        // 2026-12-05].
        let per_handle = units.iter().position(|c| {
            c.is(KindClass::PerHandle)
                && c.foreign.is_some()
                && c.local_name() == glue.name
                && of_module(c)
        });
        let ty = match (found, per_handle) {
            (Some(ci), _) => Ty::Remote(ci as u16),
            (None, Some(bi)) => {
                let key = units[bi].ext.handle_key().map(str::to_string);
                let Some(key) = key else {
                    // A surface written before blocks' keys were.
                    let m = units[bi].foreign.clone().unwrap_or_default();
                    out.push((
                        file,
                        Diagnostic::error(
                            "P0424",
                            glue.at,
                            format!(
                                "`{m}`'s surface doesn't name the key of its block type `{}`",
                                glue.name
                            ),
                        )
                        .help(format!(
                            "build `{m}` again with this compiler, then this mod"
                        )),
                    ));
                    continue;
                };
                if let Some(g) = &mut units[gi].glue_for {
                    g.handle_key = Some(key);
                }
                Ty::FoundHandle
            }
            (None, None) => {
                let own = units
                    .iter()
                    .any(|c| c.name == glue.name && c.runs() && c.foreign.is_none());
                let what = match &glue.module {
                    _ if own => format!(
                        "`{}` is this mod's own: it declares its functions and offers its traits where it is declared",
                        glue.name
                    ),
                    Some(m) => format!(
                        "`{m}` gives no `pub component {0}` or `pub block {0}`",
                        glue.name
                    ),
                    None => format!("there is no type `{}` to extend here", glue.name),
                };
                out.push((file, Diagnostic::error("P0424", glue.at, what)));
                continue;
            }
        };
        // Functions added to a dependency's unit are called by nothing but the trait's
        // that the same `extend` offers.
        if glue.traits.is_empty() {
            let of = (units[found.or(per_handle).expect("one was found")]
                .foreign
                .clone())
            .unwrap_or_default();
            out.push((
                file,
                Diagnostic::error(
                    "P0424",
                    glue.at,
                    format!(
                        "`{0}` is `{of}`'s: an `extend` of it offers a trait, and this one offers none",
                        glue.name
                    ),
                )
                .help(format!(
                    "offer one (`extend {}.{}: Trait {{ … }}`), or write a top-level function and give it what it reads",
                    of.replace('-', "_"),
                    glue.name
                )),
            ));
            continue;
        }
        let target = found.or(per_handle).expect("one was found");
        // Held under the name the mod holds the dependency's under (`candles.Candle`
        // when another has a `Candle` too), so two mods' units of one name, or one
        // of the mod's own, each have a holder of their own [X1].
        let held = units[target].name.clone();
        let c = &mut units[gi];
        if c.name != held {
            for f in &mut c.fns {
                if let Some(rest) = f.qualified.strip_prefix(&format!("{}.", c.name)) {
                    f.qualified = format!("{held}.{rest}");
                }
            }
            c.name = held;
        }
        c.holder = Holder::Extend(ty);
        for f in &mut c.fns {
            if let Some(me) = f.params.first_mut().filter(|p| p.name == "self") {
                me.ty = ty;
            }
        }
        for (t, at) in &glue.traits {
            match prelude.trait_named(prelude.type_name_in(&file, t)) {
                Some(i) => {
                    if offered.contains(&(target, i)) {
                        out.push((
                            file.clone(),
                            Diagnostic::error(
                                "P0402",
                                *at,
                                format!("this mod already offers `{t}` for `{}`", glue.name),
                            )
                            .help("write the trait's functions together, in one `extend`"),
                        ));
                    }
                    offered.push((target, i));
                    // A second `extend` keeps its offer: its functions are still the
                    // trait's, and no second error is said of them.
                    if c.offers.iter().all(|(have, _)| *have != i) {
                        c.offers.push((i, *at));
                    }
                }
                None => {
                    c.unknown_offers = true;
                    out.push((
                        file.clone(),
                        Diagnostic::error("P0421", *at, format!("there is no trait `{t}`")),
                    ));
                }
            }
        }
    }
    out
}

/// Each function's parameter that takes one of the mod's units (`fn take(d:
/// Door)`): its type is that component on the entity a call passes, as `entity.Door`
/// and `self` are ([`Ty::Remote`]) [the owner's decision, 2026-12-05]. Only the
/// mod's own: a dependency's unit is reached on the entity that carries it
/// (`e: Entity with Gauge`, then `e.Gauge`), and a name no unit of the mod has
/// is P0201. A dependency's function, from its surface, takes its own mod's.
pub fn unit_params(prelude: &HostPrelude, units: &mut [UnitSig]) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    for gi in 0..units.len() {
        let foreign = units[gi].foreign.clone();
        let file = units[gi].file.clone();
        for fi in 0..units[gi].fns.len() {
            for pi in 0..units[gi].fns[fi].params.len() {
                let Some((name, at)) = units[gi].fns[fi].params[pi].held.clone() else {
                    continue;
                };
                // As the mod holds it: a dependency's surface names its own mod's
                // units bare [X1].
                let held = match &foreign {
                    Some(m) => prelude.unit_name("", Some(m), &name),
                    None => name.clone(),
                };
                let found = units
                    .iter()
                    .position(|c| c.is_attached() && c.name == held && c.foreign == foreign);
                let ty = match found {
                    Some(ci) => Ty::Remote(ci as u16),
                    None => {
                        if foreign.is_none() {
                            out.push((file.clone(), no_unit_param(prelude, units, &name, at)));
                        }
                        Ty::Error
                    }
                };
                let p = &mut units[gi].fns[fi].params[pi];
                p.ty = match p.ty {
                    Ty::Opt(_) if !ty.is_error() => Ty::opt(ty),
                    Ty::List(_) if !ty.is_error() => Ty::list(ty),
                    _ => ty,
                };
            }
        }
    }
    out
}

/// P0201 for a parameter's type `name` that is none of the mod's units: a
/// dependency's unit, which a parameter doesn't take, or no unit at all.
fn no_unit_param(
    prelude: &HostPrelude,
    units: &[UnitSig],
    name: &str,
    at: TextRange,
) -> Diagnostic {
    if let Some(c) = units
        .iter()
        .find(|c| c.is_attached() && c.foreign.is_some() && c.name == name)
    {
        let m = c.foreign.as_deref().unwrap_or_default().replace('-', "_");
        let local = c.local_name().to_string();
        return Diagnostic::error(
            "P0201",
            at,
            format!(
                "`{name}` is `{m}`'s {}, and a parameter takes only this mod's own",
                c.noun(prelude)
            ),
        )
        .help(format!(
            "take the {} that carries it, `e: Entity with {name}`, and reach it there as `e.{local}`",
            prelude.words().noun("carrier")
        ));
    }
    let mut d = crate::diag::common::no_type(at, name);
    // The mod's own units, and its types a parameter may name.
    let known = units
        .iter()
        .filter(|c| c.is_attached() && c.foreign.is_none())
        .map(|c| c.name.as_str())
        .chain(prelude.structs.iter().map(|s| s.name.as_str()));
    if let Some(close) = closest(name, known) {
        d = d.help(format!("did you mean `{close}`?"));
    }
    d
}

/// Whether `c` is a glue mod's holder for a dependency's unit that was found:
/// what offers its traits for that unit's type [X3; crossmod-1 G].
pub fn is_glue(c: &UnitSig) -> bool {
    c.glue_for.is_some() && matches!(c.holder, Holder::Extend(Ty::Remote(_) | Ty::FoundHandle))
}

/// Whether `c` is a glue mod's holder for a dependency's block type: what offers
/// its traits for that type, run on one of its blocks [X3; the owner's decision,
/// 2026-12-05]. Its type's key is its [`Glue::block`].
pub fn is_glue_handle(c: &UnitSig) -> bool {
    is_glue(c) && c.holder == Holder::Extend(Ty::FoundHandle)
}

/// What only the whole mod can say of its declarations: each struct has what its
/// traits promise ([`check_traits`]), and no two declarations make one engine key
/// ([`key_collisions`]). `conserved` are the mod's conserved types: name, where it is
/// declared, and its file; `dialect` takes what a per-handle unit needs
/// ([`crate::dialect::Dialect::handle_need`]). Each diagnostic comes with the path of
/// its file.
pub fn check_mod(
    prelude: &HostPrelude,
    units: &[UnitSig],
    conserved: &[(String, TextRange, String)],
    dialect: &dyn crate::dialect::Dialect,
    files: &[crate::trait_stub::SourceFile<'_>],
) -> Vec<(String, Diagnostic)> {
    let mut out = check_traits(prelude, units, files);
    // A unit's name is not a type's: `x.Name` would be two things. One of
    // the engine's types or plain enums may share it, as a mod's own type may
    // [X1]: in the mod's code the name is the unit.
    for c in units.iter().filter(|c| c.runs()) {
        if prelude.ty(&c.name).is_some()
            && !(Ty::builtin(&c.name).is_none()
                && !prelude.is_built_in(&c.name)
                && prelude.host_ty(&c.name) == prelude.ty(&c.name))
        {
            out.push((
                c.file.clone(),
                Diagnostic::error(
                    "P0404",
                    c.name_range,
                    format!(
                        "`{}` is already a type's name, so {} can't take it",
                        c.name,
                        crate::surface::a(c.noun(prelude))
                    ),
                ),
            ));
        }
    }
    out.extend(top_level_clashes(units));
    out.extend(key_collisions(prelude, units, conserved));
    out.extend(carried_fields(prelude));
    out.extend(needs_and_events(prelude, units, dialect));
    // A type's functions have one name each, whichever block or file adds them: a
    // struct's own and those each `extend` of it adds. A brush's and a gizmo's are
    // their own, as a unit's are: each brush has its `cell` [rung 16].
    let holders: Vec<&UnitSig> = units
        .iter()
        .filter(|c| !c.runs() && c.holder.self_ty().is_some())
        .collect();
    // Every block type a glue mod extends has one `self` type, so its key tells
    // them apart.
    let glued = |c: &UnitSig| c.glue_for.as_ref().and_then(|g| g.handle_key.clone());
    let same_type =
        |a: &UnitSig, b: &UnitSig| a.holder.self_ty() == b.holder.self_ty() && glued(a) == glued(b);
    // One trait offered for one type twice: [`glue_targets`] said so of the trait.
    let same_offer = |a: &UnitSig, b: &UnitSig| {
        is_glue(a) && (a.offers.iter()).any(|(t, _)| b.offers.iter().any(|(o, _)| o == t))
    };
    for (i, later) in holders.iter().enumerate() {
        for f in &later.fns {
            let first = holders[..i].iter().find_map(|h| {
                (same_type(h, later) && !same_offer(h, later))
                    .then(|| h.func(&f.name).map(|(_, g)| (h, g)))
                    .flatten()
            });
            let Some((h, g)) = first else { continue };
            let d = Diagnostic::error(
                "P0402",
                f.name_range,
                format!("`{}` already belongs to `{}`", f.name, later.name),
            );
            out.push((
                later.file.clone(),
                if h.file == later.file {
                    d.label(g.name_range, "declared here first")
                } else {
                    d.help(format!("the first is in {}", h.file))
                },
            ));
        }
    }
    // What the host's backend can't carry, where the declarations say it.
    out.extend(crate::limits::check_mod(prelude, units, conserved));
    out
}

/// A struct that offers one of the host's traits (Manifold's `Motion`) is handed to
/// the host as its values, written out as bytes: each field must be one those bytes
/// can carry, or the host's side would read the fields after it from the wrong
/// place. An error at the field's type. Where the host takes the trait's structs
/// at a fixed size (its profile's `types.traits`, [`patina_host::types::TraitDecl`]),
/// the values must also fit it at their largest, or the host could refuse them: an
/// error at the struct (P0851).
fn carried_fields(prelude: &HostPrelude) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    for s in prelude.structs.iter().filter(|s| !s.file.is_empty()) {
        let Some(tr) = s
            .traits
            .iter()
            .filter_map(|t| prelude.traits.get(*t as usize))
            .find(|t| t.file.is_empty())
        else {
            continue;
        };
        for (i, (field, ty)) in s.shape().fields.iter().enumerate() {
            let Some(odd) = not_carried(*ty) else {
                continue;
            };
            let at = s.field_ranges.get(i).copied().unwrap_or(s.name_range);
            let what = if odd == *ty {
                format!("`{field}` is {}", a_type(prelude, *ty))
            } else {
                format!(
                    "`{field}` is {}, which holds {}",
                    a_type(prelude, *ty),
                    a_type(prelude, odd)
                )
            };
            out.push((
                s.file.clone(),
                Diagnostic::error(
                    "P0427",
                    at,
                    format!(
                        "{what}, and a `{}` can't carry one: the {} keeps it as plain values",
                        tr.name,
                        prelude.words().noun("host")
                    ),
                )
                .help(format!(
                    "a struct offering `{}` holds numbers, quantities, bools, enum cases, places, and structs or `?` of those; keep anything else in the {} that starts it",
                    tr.name,
                    prelude.words().noun("holder")
                )),
            ));
        }
        let shape = s.shape();
        let size = s.ty.postcard_size();
        let limit = prelude
            .surface
            .types
            .traits
            .get(&tr.name)
            .and_then(|t| t.bytes);
        if let Some(limit) = limit
            && size > limit
        {
            let each: Vec<String> = shape
                .fields
                .iter()
                .map(|(f, t)| format!("`{f}` {}", t.postcard_size()))
                .collect();
            out.push((
                s.file.clone(),
                Diagnostic::error(
                    "P0851",
                    s.name_range,
                    format!(
                        "`{}`'s values can take up to {size} bytes, and the {} takes a `{}` of at most {limit}",
                        s.name,
                        prelude.words().noun("host"),
                        tr.name
                    ),
                )
                .help(format!(
                    "At their largest, in bytes: {}. A number takes up to 10, a place 24, a float or quantity 8. Split it into two structs offering `{}`, or keep the values it doesn't need in the {} that hands it over.",
                    each.join(", "),
                    tr.name,
                    prelude.words().noun("holder")
                )),
            ));
        }
    }
    out
}

/// The first type in `ty` (itself, or something it holds) that a value handed to
/// the host as bytes can't carry: text, an entity, an asset, a task, an amount.
fn not_carried(ty: Ty) -> Option<Ty> {
    match ty {
        Ty::Int | Ty::Bool | Ty::Enum(_) | Ty::Error => None,
        t if t.is_floating() => None,
        Ty::Host(h) if h.repr.layout().is_some_and(|l| l.plain) => None,
        Ty::Opt(t) => not_carried(*t),
        Ty::Struct(s) => s.fields.iter().find_map(|(_, t)| not_carried(*t)),
        Ty::Payload(p) => p
            .cases
            .iter()
            .flat_map(|(_, fields)| fields.iter())
            .find_map(|(_, t)| not_carried(*t)),
        other => Some(other),
    }
}

/// Declarations of one kind that each make a key: name, where it is, its file.
type Keyed<'a> = Vec<(&'a str, TextRange, &'a str)>;

/// The engine names a unit's parts, a motion kind and an amount kind by the
/// declaration's name in snake case ([`crate::items::snake`]), so two names that
/// spell alike there (`CoinPurse` and `Coin_purse`) would share one key, and one
/// would be read with the other's codec. An error at the second of the two.
fn key_collisions(
    prelude: &HostPrelude,
    units: &[UnitSig],
    conserved: &[(String, TextRange, String)],
) -> Vec<(String, Diagnostic)> {
    let host = prelude.words().noun("host");
    // What makes a key: what it is, and each one's name, place and file.
    let kinds: [(&str, Keyed<'_>); 3] = [
        (
            // The host's word for a unit on a carrier (Manifold's `component`).
            prelude
                .surface
                .kind_words(crate::kinds::KindClass::Attached)
                .next()
                .unwrap_or("unit"),
            // A dependency's is keyed in its own mod's namespace.
            units
                .iter()
                .filter(|c| c.is_attached() && c.foreign.is_none())
                .map(|c| (c.name.as_str(), c.name_range, c.file.as_str()))
                .collect(),
        ),
        // A struct handed to the host as a trait is a kind of its own there (a
        // motion). A dependency's is its own mod's key.
        (
            "struct",
            prelude
                .structs
                .iter()
                .filter(|s| {
                    !s.file.is_empty() && !s.traits.is_empty() && !prelude.is_foreign(&s.name)
                })
                .map(|s| (s.name.as_str(), s.name_range, s.file.as_str()))
                .collect(),
        ),
        (
            // The host's word for a conserved type (Manifold's `amount`).
            prelude
                .surface
                .kind_words(crate::kinds::KindClass::Conserved)
                .next()
                .unwrap_or("conserved type"),
            conserved
                .iter()
                .map(|(n, r, f)| (n.as_str(), *r, f.as_str()))
                .collect(),
        ),
    ];
    let mut out = Vec::new();
    for (what, mut named) in kinds {
        named.sort_by_key(|(_, r, f)| (*f, r.start));
        for (i, (name, range, file)) in named.iter().enumerate() {
            let key = crate::items::snake(name);
            let Some((first, first_range, first_file)) = named[..i]
                .iter()
                .find(|(n, _, _)| n != name && crate::items::snake(n) == key)
            else {
                continue;
            };
            let mut d = Diagnostic::error(
                "P0415",
                *range,
                format!(
                    "`{name}` and `{first}` are one {what} to the {host}: both are `{key}` there"
                ),
            )
            .help(format!(
                "the {host} names a {what} by its name in small letters with `_` between the words: rename one of them"
            ));
            if first_file == file {
                d = d.label(*first_range, format!("`{first}` is declared here"));
            } else {
                d = d.help(format!(
                    "the {host} names a {what} by its name in small letters with `_` between the words: rename one of them (`{first}` is in {first_file})"
                ));
            }
            out.push((file.to_string(), d));
        }
    }
    out
}

/// What a unit needs and hears exists: the unit a `needs` names, and the
/// event of `on hinge.opened` among those `Hinge` declares. Said where each is
/// declared, used or not.
///
/// A `needs` may name a dependency's `pub` unit (K2a), whose `pub` events a
/// handler hears (K2b). `P0607` is kept for the rule that belongs here: a handler of
/// another mod's `pub` event is an error at the event's name when that mod is not
/// under `[deps]` in mod.toml, since the engine delivers such an event only to mods
/// that list its raiser (and name its key). A dependency's unit is known only
/// through its surface, so no such handler can be written yet. There is no central
/// list of codes: `P0606` (an asset of a mod that is no dependency) is the code
/// before it.
fn needs_and_events(
    prelude: &HostPrelude,
    units: &[UnitSig],
    dialect: &dyn crate::dialect::Dialect,
) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    // Each unit a type alias of the mod's names: one of the mod's or a
    // dependency's, a part of the engine's an entity may have, or a `pub` trait.
    // Said at the alias, once, and not where it is used [F12, F16].
    let public_trait = |name: &str| {
        prelude.traits.iter().any(|t| t.name == name)
            && (prelude.is_foreign(name) || prelude.publics.contains(name))
    };
    let aliased = |name: &str| {
        prelude
            .aliases
            .iter()
            .any(|a| a.origin.is_none() && a.own_with.iter().any(|(w, _)| w == name))
    };
    for a in prelude.aliases.iter().filter(|a| a.origin.is_none()) {
        for (name, range) in &a.own_with {
            if units.iter().any(|x| x.is_attached() && x.name == *name)
                || host_part(prelude, name)
                || public_trait(name)
            {
                continue;
            }
            let known = units
                .iter()
                .filter(|c| c.is_attached())
                .map(|c| c.name.as_str());
            let mut d = Diagnostic::error(
                "P0210",
                *range,
                format!("there is no {} `{name}`", prelude.words().noun("holder")),
            );
            if let Some(close) = closest(name, known) {
                d = d.help(format!("did you mean `{close}`?"));
            }
            out.push((a.file.clone(), d));
        }
    }
    // The mod's own: a dependency's is named only on another entity [X4].
    let real = |name: &str| {
        units
            .iter()
            .find(|c| c.is_attached() && c.foreign.is_none() && c.name == name)
    };
    for c in units {
        // What a var keeps (`var hill: Zone?`) is a unit, the mod's or a
        // dependency's [M1].
        for v in &c.vars {
            let Some((name, range)) = &v.held else {
                continue;
            };
            if units.iter().any(|x| x.is_attached() && x.name == *name) {
                if !matches!(v.ty, Ty::Opt(_)) {
                    out.push((
                        c.file.clone(),
                        Diagnostic::error(
                            "P0407",
                            *range,
                            format!(
                                "{} var keeps a `{name}` as `{name}?`: it is `none` until code sets it, and again once its {} is gone",
                                crate::surface::a(c.noun(prelude)),
                                prelude.words().noun("carrier")
                            ),
                        )
                        .help(format!("write `var {}: {name}? = none`", v.name)),
                    ));
                }
                continue;
            }
            let known = units
                .iter()
                .filter(|c| c.is_attached())
                .map(|c| c.name.as_str());
            let mut d = crate::diag::common::no_type(*range, name);
            if let Some(close) = closest(name, known) {
                d = d.help(format!("did you mean `{close}`?"));
            }
            out.push((c.file.clone(), d));
        }
        // What a setting's thing must carry is a unit of the mod; so is the
        // type of a setting that points at a placed thing, unless it is one of the
        // engine's (`Marker`).
        for s in &c.settings {
            let known = || {
                units
                    .iter()
                    .filter(|c| c.is_attached())
                    .map(|c| c.name.as_str())
            };
            for (name, range) in &s.with {
                // `Prefab with Zone`: the mod's unit or a dependency's [M1].
                if units.iter().any(|x| x.is_attached() && x.name == *name) {
                    continue;
                }
                let mut d = Diagnostic::error(
                    "P0210",
                    *range,
                    format!("there is no {} `{name}`", prelude.words().noun("holder")),
                );
                if let Some(close) = closest(name, known()) {
                    d = d.help(format!("did you mean `{close}`?"));
                }
                out.push((c.file.clone(), d));
            }
            // A dependency's unit too: a placed thing carrying it [K2d].
            if let Some((name, range)) = &s.named
                && real(name).is_none()
                && !units
                    .iter()
                    .any(|c| c.is_attached() && c.foreign.is_some() && c.name == *name)
                && prelude.host_ty(name).is_none()
            {
                let mut d = crate::diag::common::no_type(*range, name);
                if let Some(close) = closest(name, known()) {
                    d = d.help(format!("did you mean `{close}`?"));
                }
                out.push((c.file.clone(), d));
            }
        }
        // What a parameter's `with` names is a unit (the mod's or a
        // dependency's): a handler whose `with` names none would run for everyone.
        let params = c
            .handlers
            .iter()
            .flat_map(|h| h.params.iter().map(|p| (p, true)))
            .chain(c.fns.iter().flat_map(|f| {
                let handler = f.of_handler.is_some();
                f.params.iter().map(move |p| (p, handler))
            }));
        for (p, handler) in params {
            for (name, range) in p.with.iter().zip(&p.with_ranges) {
                if units.iter().any(|x| x.is_attached() && x.name == *name)
                    || host_part(prelude, name)
                    || (aliased(name) && !public_trait(name))
                {
                    continue;
                }
                // A `pub` trait (the mod's or a dependency's): a handler's parameter
                // names the thing on the entity that offers it, and runs only where
                // there is one [X3; trait-remainders].
                let public_trait = prelude.traits.iter().any(|t| t.name == *name)
                    && (prelude.is_foreign(name) || prelude.publics.contains(name));
                if public_trait && handler {
                    continue;
                }
                if public_trait {
                    out.push((
                        c.file.clone(),
                        Diagnostic::error(
                            "P0210",
                            *range,
                            format!("`{name}` is a trait: a function's parameter can't be `with` it"),
                        )
                        .help(format!(
                            "take an `Entity`, and ask for it with `if let e: Entity with {name} = it` or `it.{name}?`"
                        )),
                    ));
                    continue;
                }
                let words = prelude.words();
                let d = match units.iter().find(|x| x.name == *name) {
                    Some(x) => Diagnostic::error(
                        "P0210",
                        *range,
                        format!(
                            "`{name}` is {}, not {}",
                            match x.holder {
                                Holder::Struct(_) => "a struct".to_string(),
                                Holder::Kind(k) if k.class() == KindClass::PerHandle => {
                                    let word = k.word(prelude.words().0).unwrap_or("kind");
                                    format!("{} type", crate::surface::a(word))
                                }
                                _ => "a type".to_string(),
                            },
                            crate::surface::a(words.noun("holder")),
                        ),
                    )
                    .help(format!(
                        "`with` names {}: what {} carries",
                        words.noun("holders"),
                        crate::surface::a(words.noun("carrier"))
                    )),
                    None if prelude.unit_clash(name).is_some() => {
                        let (a, b) = prelude.unit_clash(name).unwrap_or_default();
                        clash_error(name, words.noun("holder"), a, b, *range)
                    }
                    None => {
                        let known = units
                            .iter()
                            .filter(|c| c.is_attached())
                            .map(|c| c.name.as_str());
                        let d = Diagnostic::error(
                            "P0210",
                            *range,
                            format!("there is no {} `{name}`", words.noun("holder")),
                        );
                        match closest(name, known) {
                            Some(close) => d.help(format!("did you mean `{close}`?")),
                            None => d,
                        }
                    }
                };
                out.push((c.file.clone(), d));
            }
        }
        for n in &c.needs {
            // What a per-handle unit needs is kept where the host keeps its handle's
            // state: the host's rules take it [B3].
            if c.is(KindClass::PerHandle)
                && let Some(ds) = dialect.handle_need(prelude, c, n, real(&n.unit))
            {
                out.extend(ds.into_iter().map(|d| (c.file.clone(), d)));
                continue;
            }
            if real(&n.unit).is_some() || host_part(prelude, &n.unit) {
                continue;
            }
            // A dependency's `pub` unit: the run needs it on its entity, calls
            // its `pub` functions there through the host and hears its `pub` events
            // [K2a, K2b; base-lib-1]. Client code and a block can't yet: their runs
            // reach only the mod's own parts.
            if let Some(module) = units
                .iter()
                .find(|x| x.is_attached() && x.name == n.unit)
                .and_then(|x| x.foreign.as_deref())
            {
                if c.local_side.is_some() || c.is(KindClass::PerHandle) {
                    out.push((
                        c.file.clone(),
                        Diagnostic::error(
                            "P0223",
                            n.unit_range,
                            format!(
                                "`{}` is `{module}`'s: {} needs only its own mod's {}",
                                n.unit,
                                if c.is(KindClass::PerHandle) {
                                    crate::surface::a(c.noun(prelude))
                                } else {
                                    prelude.words().noun("local code").to_string()
                                },
                                prelude.words().noun("holders")
                            ),
                        )
                        .help(format!(
                            "call it on the entity instead: `entity.{}.…` with `with {}`",
                            n.unit, n.unit
                        )),
                    ));
                }
                continue;
            }
            if let Some((a, b)) = prelude.unit_clash(&n.unit) {
                out.push((
                    c.file.clone(),
                    clash_error(&n.unit, prelude.words().noun("holder"), a, b, n.unit_range),
                ));
                continue;
            }
            let known = units
                .iter()
                .filter(|c| c.is_attached())
                .map(|c| c.name.as_str());
            let mut d = Diagnostic::error(
                "P0210",
                n.unit_range,
                format!(
                    "there is no {} `{}`",
                    prelude.words().noun("holder"),
                    n.unit
                ),
            );
            if let Some(close) = closest(&n.unit, known) {
                d = d.help(format!("did you mean `{close}`?"));
            }
            out.push((c.file.clone(), d));
        }
        for h in &c.handlers {
            let Some((owner, event)) = &h.script else {
                continue;
            };
            // A block's events are raised on its own cells: another holder's
            // never reaches one.
            if c.is(KindClass::PerHandle) && *owner != c.name {
                out.push((
                    c.file.clone(),
                    Diagnostic::error(
                        "P0478",
                        h.event_range,
                        format!(
                            "{} hears only the events it raises on its own cells, not `{}`",
                            crate::surface::a(c.noun(prelude)),
                            h.event
                        ),
                    )
                    .help(format!(
                        "hear it in {}, or raise an event of `{}`'s own on the cell",
                        crate::surface::a(prelude.words().noun("holder")),
                        c.name
                    )),
                ));
                continue;
            }
            // A trait's event, on a host that carries no raise back to a handler.
            if owner_trait(owner).is_some()
                && prelude.limits.lacks(crate::limits::Lack::Events)
                && let Some(d) =
                    crate::limits::refusal(crate::limits::Lack::Events, h.event_range, &h.event)
            {
                out.push((c.file.clone(), d));
                continue;
            }
            // A placed thing that carries none of the mod's units, nor a
            // dependency's [K2d], has no events to hear.
            if let Some(i) = h.source
                && real(owner).is_none()
                && !units
                    .iter()
                    .any(|x| x.is_attached() && x.foreign.is_some() && x.name == *owner)
            {
                let mut d = Diagnostic::error(
                    "P0501",
                    h.event_range,
                    format!("there is no event `{}`", h.event),
                );
                if prelude.host_ty(owner).is_some() {
                    d = d.help(format!(
                        "`{}` is {owner}, which has no events: a setting whose type is one of the mod's components hears that component's",
                        c.settings[i].name,
                        owner = a_type(prelude, prelude.host_ty(owner).unwrap_or(Ty::Error)),
                    ));
                }
                out.push((c.file.clone(), d));
                continue;
            }
            // An unknown unit is the `needs` line's error. A dependency's
            // unit lists only its `pub` events [K2b].
            let Some(of) = real(owner).or_else(|| {
                units
                    .iter()
                    .find(|x| x.is_attached() && x.foreign.is_some() && x.name == *owner)
            }) else {
                continue;
            };
            if of.events.iter().any(|e| e.name == *event) {
                // A host that carries no raise back to a handler refuses the handler.
                if prelude.limits.lacks(crate::limits::Lack::Events)
                    && let Some(d) = crate::limits::refusal(
                        crate::limits::Lack::Events,
                        h.event_range,
                        &format!("{owner}.{event}"),
                    )
                {
                    out.push((c.file.clone(), d));
                    continue;
                }
                if let Some(module) = &of.foreign
                    && let Some(why) = prelude.deprecated.get(&format!("{owner}.{event}"))
                {
                    out.push((
                        c.file.clone(),
                        crate::check::deprecated_use(h.event_range, event, module, why),
                    ));
                }
                continue;
            }
            let known: Vec<&str> = of.events.iter().map(|e| e.name.as_str()).collect();
            let mut d = Diagnostic::error(
                "P0501",
                h.event_range,
                format!("`{owner}` has no event `{event}`"),
            );
            d = match closest(event, known.iter().copied()) {
                Some(close) => d.help(format!("did you mean `{close}`?")),
                None if known.is_empty() => {
                    d.help(format!("`{owner}` declares no events: `event {event}`"))
                }
                None => d.help(format!("events of `{owner}`: {}", known.join(", "))),
            };
            out.push((c.file.clone(), d));
        }
    }
    out
}

/// `on <scope>.<event>` (Manifold's `on realm.happened`): the attached unit of the mod
/// that declares `<event>`, which such a unit raises on the scope's carrier, where the
/// handler's unit sits too, for a scope word the profile declares
/// ([`patina_host::surface::SurfaceProfile::scopes`]) [O8; rung 13]. One that no unit
/// declares, or that two do, is an error at the handler.
pub fn scope_events(prelude: &HostPrelude, units: &mut [UnitSig]) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    let declared: Vec<(String, String)> = units
        .iter()
        .filter(|c| c.is_attached())
        .flat_map(|c| {
            c.events
                .iter()
                .map(move |e| (c.name.clone(), e.name.clone()))
        })
        .collect();
    for c in units.iter_mut() {
        let file = c.file.clone();
        for h in &mut c.handlers {
            let Some((of, ev)) = &h.script else { continue };
            if !prelude.surface.scopes.contains(of) {
                continue;
            }
            let scope = of.clone();
            let by: Vec<&String> = declared
                .iter()
                .filter(|(_, e)| e == ev)
                .map(|(c, _)| c)
                .collect();
            match by.as_slice() {
                [one] => h.script = Some(((*one).clone(), ev.clone())),
                [] => out.push((
                    file.clone(),
                    Diagnostic::error(
                        "P0501",
                        h.event_range,
                        format!("there is no event `{scope}.{ev}`"),
                    )
                    .help(format!(
                        "a {scope}'s events are its components': declare `event {ev}(…)` in one of this mod's {scope} components"
                    )),
                )),
                many => out.push((
                    file.clone(),
                    Diagnostic::error(
                        "P0501",
                        h.event_range,
                        format!(
                            "`{scope}.{ev}` could be {}'s: name the {scope}'s events once",
                            many.iter().map(|c| format!("`{c}`")).collect::<Vec<_>>().join(" or ")
                        ),
                    ),
                )),
            }
        }
    }
    out
}

/// Each struct and unit of the mod offers its traits: every function a trait
/// promises, with exactly its types, unless the trait gives a default [X3]. A
/// missing function's error (P0425) comes with the fix that writes it, where `files`
/// has the offerer's file ([`crate::trait_stub`]).
pub fn check_traits(
    prelude: &HostPrelude,
    units: &[UnitSig],
    files: &[crate::trait_stub::SourceFile<'_>],
) -> Vec<(String, Diagnostic)> {
    check_offers(prelude, units, files, true)
}

/// The offers of `units` alone, checked as [`check_traits`] checks them: a
/// dependency's units, which another toolchain declared. The dependent's own
/// structs, in `prelude` beside them, are its own check's [stage 39].
pub fn check_unit_offers(prelude: &HostPrelude, units: &[UnitSig]) -> Vec<(String, Diagnostic)> {
    check_offers(prelude, units, &[], false)
}

/// [`check_traits`], the mod's structs checked too when `structs` says so.
fn check_offers(
    prelude: &HostPrelude,
    units: &[UnitSig],
    files: &[crate::trait_stub::SourceFile<'_>],
    structs: bool,
) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    // Who offers what: each struct (its functions take `self` first) and each
    // unit that names a trait.
    struct Offerer<'a> {
        name: &'a str,
        file: &'a str,
        at: TextRange,
        holder: Option<&'a UnitSig>,
        skip: usize,
        traits: Vec<u16>,
    }
    let mut offerers: Vec<Offerer<'_>> = Vec::new();
    for s in prelude
        .structs
        .iter()
        .filter(|s| structs && !s.file.is_empty())
    {
        if prelude.is_foreign(&s.name) {
            continue;
        }
        offerers.push(Offerer {
            name: &s.name,
            file: &s.file,
            at: s.name_range,
            holder: units.iter().find(|c| c.holder == Holder::Struct(s.ty)),
            skip: 1,
            traits: s.traits.clone(),
        });
    }
    for c in units.iter().filter(|c| c.runs()) {
        offerers.push(Offerer {
            name: &c.name,
            file: &c.file,
            at: c.name_range,
            holder: Some(c),
            skip: 0,
            traits: c.offers.iter().map(|(t, _)| *t).collect(),
        });
    }
    // A glue mod's, for a dependency's unit: its functions take `self` first
    // [crossmod-1 G].
    for c in units.iter().filter(|c| is_glue(c)) {
        offerers.push(Offerer {
            name: &c.name,
            file: &c.file,
            at: c.name_range,
            holder: Some(c),
            skip: 1,
            traits: c.offers.iter().map(|(t, _)| *t).collect(),
        });
    }
    for s in offerers {
        let holder = s.holder;
        for &t in &s.traits {
            let Some(tr) = prelude.traits.get(t as usize) else {
                continue;
            };
            // "the engine's `Motion`" where the mod has a trait of the name.
            let tname = prelude.trait_name(t);
            for tf in &tr.fns {
                let found = holder
                    .and_then(|h| h.func(&tf.name))
                    .map(|(_, f)| f)
                    .filter(|f| f.default_of.is_none());
                let want = format!(
                    "fn {}({}){}{}",
                    tf.name,
                    tf.params
                        .iter()
                        .map(|(n, ty)| format!("{n}: {}", type_name(prelude, *ty)))
                        .collect::<Vec<_>>()
                        .join(", "),
                    if tf.ret == Ty::Unit {
                        String::new()
                    } else {
                        format!(" -> {}", type_name(prelude, tf.ret))
                    },
                    match tf.fails {
                        Some(e) => format!(" fails {}", type_name(prelude, e)),
                        None => String::new(),
                    }
                ) + if tf.acts { " acts" } else { "" };
                // Code, as it is written: `engine.Body` for the engine's hidden type.
                let want = crate::diag::as_code(&want);
                // A default of the same name from another of its traits: neither
                // answers for both, so the offerer writes the one that does.
                let other = s.traits.iter().find(|&&o| {
                    o > t
                        && prelude.traits.get(o as usize).is_some_and(|o| {
                            o.fns.iter().any(|f| f.has_default && f.name == tf.name)
                        })
                });
                match found {
                    None if tf.has_default && other.is_some() => {
                        let other = prelude.trait_name(*other.expect("the other trait"));
                        let d = Diagnostic::error(
                            "P0425",
                            s.at,
                            format!(
                                "`{}` offers `{tname}` and `{other}`, which each give a `{}` of their own, so it needs its own",
                                s.name, tf.name
                            ),
                        )
                        .help(format!("add `{want} {{ … }}` to `{}`", s.name));
                        let d = match crate::trait_stub::edit(files, s.file, s.at, &want) {
                            Some((at, text)) => d.fix(format!("Add `{}`", tf.name), at, text),
                            None => d,
                        };
                        out.push((s.file.to_string(), d));
                    }
                    None if tf.has_default => {}
                    None => {
                        let d = Diagnostic::error(
                            "P0425",
                            s.at,
                            format!("`{}` offers `{}`, so it needs `{}`", s.name, tname, tf.name),
                        )
                        .help(format!("add `{want} {{ … }}` to `{}`", s.name));
                        let d = match crate::trait_stub::edit(files, s.file, s.at, &want) {
                            Some((at, text)) => d.fix(format!("Add `{}`", tf.name), at, text),
                            None => d,
                        };
                        out.push((s.file.to_string(), d));
                    }
                    // A trait's function is as open as the trait: any mod that
                    // names the trait reaches it through the offer, so it can't be
                    // limited to its own mod. The engine refuses another mod's
                    // call of an internal function on every route, a trait's too.
                    Some(f) if f.internal => out.push((
                        s.file.to_string(),
                        Diagnostic::error(
                            "P0429",
                            f.name_range,
                            format!(
                                "`{}` is `{}`'s `{}`, so it can't be `internal`",
                                f.name, tname, tf.name
                            ),
                        )
                        .help(format!(
                            "drop `internal`: any mod that names `{}` calls `{}` through it",
                            tname, tf.name
                        )),
                    )),
                    Some(f) => {
                        let params: Vec<Ty> = f.params.iter().skip(s.skip).map(|p| p.ty).collect();
                        let wanted: Vec<Ty> = tf.params.iter().map(|(_, t)| *t).collect();
                        // Exactly its types, and it fails with exactly what the
                        // trait says, or not at all [X3]: a caller written against
                        // the trait takes what the trait's function gives.
                        let unknown = params.iter().chain(&wanted).any(|t| t.is_error());
                        if unknown {
                            // A type that names nothing is said where it is written.
                        } else if params != wanted || f.fails != tf.fails || f.acts != tf.acts {
                            out.push((
                                s.file.to_string(),
                                Diagnostic::error(
                                    "P0426",
                                    f.name_range,
                                    format!(
                                        "`{}` must be exactly as `{}` says: `{want}`",
                                        f.name, tname
                                    ),
                                ),
                            ));
                        } else if f.ret != tf.ret && !f.ret.is_error() && !tf.ret.is_error() {
                            // Only what it gives back differs: say that, where the
                            // result's type is written.
                            let gives = crate::diag::as_code(&type_name(prelude, tf.ret));
                            let d = Diagnostic::error(
                                "P0428",
                                f.ret_range,
                                if tf.ret == Ty::Unit {
                                    format!(
                                        "`{}` must return nothing, as `{}` says.",
                                        f.name, tname
                                    )
                                } else {
                                    format!(
                                        "`{}` must return `{gives}`, as `{}` says.",
                                        f.name, tname
                                    )
                                },
                            )
                            .help(format!(
                                "A trait's functions are a promise: every type that says it is {} has them, with exactly these types.",
                                tname
                            ));
                            // Where a result's type is written, the fix writes the
                            // trait's there.
                            let d = if f.ret != Ty::Unit && tf.ret != Ty::Unit {
                                d.fix(format!("Return {gives}"), f.ret_range, gives.clone())
                            } else {
                                d
                            };
                            out.push((s.file.to_string(), d));
                        }
                    }
                }
            }
        }
    }
    // `acts` says a function offers a trait's function that may change the world:
    // a struct's, a unit's or a block type's, for a trait that says so [Q5;
    // trait-remainders]. (A trait's `acts` that the function leaves out is P0426
    // above.)
    for c in units {
        for f in c.fns.iter().filter(|f| f.acts && f.default_of.is_none()) {
            let acting = |t: &u16| {
                prelude.traits[*t as usize]
                    .fns
                    .iter()
                    .any(|tf| tf.name == f.name && tf.acts)
            };
            let offers = match c.holder {
                Holder::Struct(ty) => prelude
                    .structs
                    .iter()
                    .find(|s| s.ty == ty)
                    .is_some_and(|s| s.traits.iter().any(acting)),
                _ => c.offers.iter().map(|(t, _)| t).any(acting),
            };
            // A trait it names that isn't there is P0421 already: whether that one
            // acts can't be known.
            if offers || c.unknown_offers {
                continue;
            }
            let what = format!("`{}` offers no trait's function that acts", f.name);
            let help = match c.holder {
                Holder::Struct(_) => {
                    "Remove `acts`. A struct's other functions only work things out.".to_string()
                }
                _ => format!(
                    "Remove `acts`. {}'s own functions may change it already; `acts` says a trait's function may.",
                    capitalize(&crate::surface::a(c.noun(prelude)))
                ),
            };
            out.push((
                c.file.clone(),
                Diagnostic::error(
                    "P0444",
                    f.name_range,
                    format!("`acts` is for a function that offers a trait's acting one: {what}"),
                )
                .help(help),
            ));
        }
    }
    out
}

/// Whether trait `tr`'s defaults run in another mod than the one being built: a
/// dependency's trait, whose code stays in its own mod [stage 39].
pub fn defaults_elsewhere(prelude: &HostPrelude, tr: &crate::prelude::TraitSig) -> bool {
    crate::interface::Interface::is_surface(&tr.file) || prelude.is_foreign(&tr.name)
}

/// The functions a unit leaves to its traits' defaults, added to it as its own
/// [X3]. A default runs in the mod that declares its trait [stage 39]: for a trait
/// of the mod's own, the trait's code is compiled into each offerer that did not
/// write the function; for a dependency's trait, the offerer gets a forward, whose
/// call goes through the host to the trait's mod ([`DefaultOf::in_its_mod`]). A
/// struct offering a trait too: a call through the trait on a data value reaches its
/// default as it reaches the struct's own [rung 13]. Run once every file's items are
/// known and before anything reads the units' functions.
pub fn offered_defaults(prelude: &HostPrelude, units: &mut [UnitSig]) {
    for c in units
        .iter_mut()
        .filter(|c| c.runs() || matches!(c.holder, Holder::Struct(_)) || is_glue(c))
    {
        // A struct's traits are the prelude's record of it.
        let offers = match c.holder {
            Holder::Struct(ty) => prelude
                .structs
                .iter()
                .find(|s| s.ty == ty)
                .map(|s| s.traits.iter().map(|t| (*t, s.name_range)).collect())
                .unwrap_or_default(),
            _ => c.offers.clone(),
        };
        for &(t, at) in &offers {
            let Some(tr) = prelude.traits.get(t as usize) else {
                continue;
            };
            for tf in tr.fns.iter().filter(|f| f.has_default) {
                // A member of that name is the unit's own answer (or its own
                // mistake, said where it is declared).
                if c.member_range(&tf.name).is_some() {
                    continue;
                }
                let qualified = format!("{}.{}", c.name, tf.name);
                // A struct's function is handed the struct first, as `self`; a glue
                // mod's, the dependency's unit.
                let me = match c.holder {
                    Holder::Struct(ty) | Holder::Extend(ty) => Some(("self".to_string(), ty)),
                    _ => None,
                };
                let mut f = trait_fn_sig(tr, tf, at, qualified, me);
                if defaults_elsewhere(prelude, tr)
                    && let Some(d) = f.default_of.as_mut()
                {
                    d.in_its_mod = true;
                }
                c.fns.push(f);
            }
        }
    }
}

/// Trait `tr`'s function `tf` as a function of an offerer that leaves it out (its
/// default) or of a holder that stands for every offerer: its own code is the trait's.
pub(crate) fn trait_fn_sig(
    tr: &crate::prelude::TraitSig,
    tf: &crate::prelude::TraitFn,
    at: TextRange,
    qualified: String,
    me: Option<(String, Ty)>,
) -> FnSig {
    FnSig {
        marks: Vec::new(),
        name: tf.name.clone(),
        name_range: at,
        public: false,
        internal: false,
        params: (me.into_iter().map(|p| (p, None)))
            .chain((tf.params.iter().cloned()).zip(tf.defaults.iter().cloned()))
            .map(|((n, ty), default)| HandlerParam {
                name: n,
                name_range: at,
                label: None,
                ty,
                filter: None,
                with: Vec::new(),
                with_at: at.end,
                with_ranges: Vec::new(),
                default,
                held: None,
            })
            .collect(),
        ret: tf.ret,
        acts: tf.acts,
        fails: tf.fails,
        mints: None,
        qualified,
        member_index: usize::MAX,
        waits: false,
        waits_itself: false,
        calls: Vec::new(),
        of_handler: None,
        ret_range: at,
        wait_at: None,
        default_of: Some(DefaultOf {
            file: tr.file.clone(),
            trait_name: tr.name.clone(),
            in_its_mod: false,
            function: tf.name.clone(),
        }),
        timer: None,
        getter: None,
        held: None,
        rest: false,
    }
}

/// A holder for each of the mod's own traits with a default that nothing of the mod
/// offers: its defaults copied in, as an offering unit's are, so their code is
/// checked though nothing runs it yet [X3]. A holder of its own, checked beside the
/// mod's units and never built.
pub fn unoffered_trait_holders(prelude: &HostPrelude, units: &[UnitSig]) -> Vec<UnitSig> {
    let mut out = Vec::new();
    for (t, tr) in prelude.traits.iter().enumerate() {
        let t = t as u16;
        if tr.file.is_empty()
            || crate::interface::Interface::is_surface(&tr.file)
            || prelude.is_foreign(&tr.name)
            || !tr.fns.iter().any(|f| f.has_default)
        {
            continue;
        }
        let offered = units.iter().any(|c| c.offers.iter().any(|(o, _)| *o == t))
            || prelude.structs.iter().any(|s| s.traits.contains(&t));
        if offered {
            continue;
        }
        // Checked as an attached unit's code, the one kind every offerer can be.
        let Some(kind) = prelude.words().first_of(KindClass::Attached) else {
            continue;
        };
        let mut sig = UnitSig {
            // A name no type or value can have, as a gizmo's.
            name: format!("{} as offered", tr.name),
            name_range: tr.name_range,
            file: tr.file.clone(),
            vars: Vec::new(),
            settings: Vec::new(),
            needs: Vec::new(),
            events: Vec::new(),
            fns: Vec::new(),
            handlers: Vec::new(),
            upgrade: None,
            holder: Holder::Kind(kind),
            local_side: None,
            side: SideRole::Authority,
            offers: vec![(t, tr.name_range)],
            unknown_offers: false,
            ext: UnitExt::default(),
            public: false,
            foreign: None,
            internal_fns: Vec::new(),
            for_type: None,
            glue_for: None,
            consts: Vec::new(),
            misnamed: Vec::new(),
        };
        offered_defaults(prelude, std::slice::from_mut(&mut sig));
        // The trait's other functions, which every offerer has and a default calls.
        for tf in tr.fns.iter().filter(|f| !f.has_default) {
            let qualified = format!("{}.{}", sig.name, tf.name);
            let mut f = trait_fn_sig(tr, tf, tr.name_range, qualified, None);
            f.default_of = None;
            sig.fns.push(f);
        }
        out.push(sig);
    }
    out
}

/// A trait's function can't `wait` [X3]: whoever calls it through the trait is in
/// the middle of its own run. Run after [`crate::waits::settle`].
pub fn trait_waits(prelude: &HostPrelude, units: &[UnitSig]) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    for c in units.iter().filter(|c| c.runs()) {
        for &(t, _) in &c.offers {
            let Some(tr) = prelude.traits.get(t as usize) else {
                continue;
            };
            for tf in &tr.fns {
                let Some((_, f)) = c.func(&tf.name) else {
                    continue;
                };
                if !f.waits {
                    continue;
                }
                let (at, message) = match f.wait_at {
                    Some(at) => (
                        at,
                        format!(
                            "`{}` is one of `{}`'s functions, and a trait's function can't `wait`.",
                            f.name, tr.name
                        ),
                    ),
                    None => (
                        f.name_range,
                        format!(
                            "`{}` is one of `{}`'s functions, and a trait's function can't `wait`: it calls a function that does.",
                            f.name, tr.name
                        ),
                    ),
                };
                out.push((
                    c.file.clone(),
                    Diagnostic::error("P0818", at, message)
                        .help("Put the waiting part in its own function and `start` it."),
                ));
            }
        }
    }
    out
}

/// A type's name with the prelude's names, for messages.
pub fn type_name(prelude: &HostPrelude, ty: Ty) -> String {
    type_name_with(prelude, &[], ty)
}

/// [`type_name`], a conserved type's name read from `conserved`, the mod's own in order.
pub(crate) fn type_name_with(
    prelude: &HostPrelude,
    conserved: &[(String, TextRange, String)],
    ty: Ty,
) -> String {
    struct N<'a>(&'a HostPrelude, &'a [(String, TextRange, String)]);
    impl crate::ty::Names for N<'_> {
        fn host_type_name(&self, id: u16) -> String {
            self.0.type_name(id)
        }
        fn enum_name(&self, id: u16) -> String {
            self.0.enum_name(id)
        }
        fn unit_name(&self, _: u16) -> String {
            "?".into()
        }
        fn conserved_name(&self, id: u16) -> String {
            let named = self.1.get(usize::from(id));
            named.map_or_else(|| "?".into(), |(name, ..)| name.clone())
        }
        fn trait_name(&self, id: u16) -> String {
            self.0.trait_name(id)
        }
        fn hidden(&self, ty: Ty) -> bool {
            self.0.hidden_payload(ty)
        }
        fn host_named(&self, name: &str) -> String {
            crate::diag::host_named(self.0.words().host(), name)
        }
    }
    ty.name(&N(prelude, conserved))
}

pub(crate) fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_ascii_uppercase().to_string() + c.as_str(),
        None => String::new(),
    }
}

/// A type's name starts with a capital letter [C8]: a unit, a struct, an enum,
/// a trait, an amount.
fn type_name_check(kind: &str, name: &SyntaxToken, diags: &mut Vec<Diagnostic>) {
    if is_capitalized(&name.text) {
        return;
    }
    let fixed = capitalize(&name.text);
    diags.push(
        Diagnostic::error(
            "P0401",
            name.range,
            format!("{kind} names are Capitalized: `{}`", name.text),
        )
        .help("start it with a capital letter: only values, fields and functions start with a small one")
        .fix(format!("rename it `{fixed}`"), name.range, fixed),
    );
}

/// Whether the fix of error `code` writes a declared name another way, so that its uses
/// are to follow it.
pub fn respells(code: &str) -> bool {
    matches!(code.strip_prefix("P0"), Some("401" | "405"))
}

/// A value's name starts with a small letter [C8]: a var, a setting, a function, a
/// field, an enum's case, a parameter, a local, a `needs` name, an event.
pub(crate) fn lower_name_check(name: &SyntaxToken, diags: &mut Vec<Diagnostic>) {
    if is_capitalized(&name.text) {
        diags.push(
            Diagnostic::error(
                "P0405",
                name.range,
                format!(
                    "values and fields start with a small letter: `{}`",
                    name.text
                ),
            )
            .fix(
                format!("rename it `{}`", snake_name(&name.text)),
                name.range,
                snake_name(&name.text),
            ),
        );
    }
}

/// A name code reads bare is no mod's name: not the mod's own, nor a dependency's
/// as code writes it (`base_logic` for `base-logic`), since `base_logic.Zone` names
/// the mod's type [X1]. A var, a setting, a function, a parameter, a local, a
/// `needs` name, an event. A field, a case and a label are read after a `.` or a
/// value, so they may be any word. P0232.
pub(crate) fn mod_name_check(
    prelude: &HostPrelude,
    name: &SyntaxToken,
    diags: &mut Vec<Diagnostic>,
) {
    let Some(&id) = prelude.mods_written(&name.text).first() else {
        return;
    };
    let whose = if id == prelude.module {
        "this mod's".to_string()
    } else {
        format!("the name of `{id}`, a mod this one depends on, and")
    };
    let said = if id == prelude.module {
        format!(
            "`{}` is {whose} own name, which code uses to name its things (`{}.…`)",
            name.text, name.text
        )
    } else {
        format!(
            "`{}` is {whose} code names its things by it (`{}.…`)",
            name.text, name.text
        )
    };
    diags.push(
        Diagnostic::error("P0232", name.range, said)
            .help("a mod's name stays its own wherever code is written: give this another name"),
    );
}

/// A capitalized value's name in snake case, as a value's name is written [C8]:
/// `MaxHeight` is `max_height`, `HTTPPort` is `http_port`, `X` is `x`.
fn snake_name(name: &str) -> String {
    let cs: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, &c) in cs.iter().enumerate() {
        if c.is_uppercase() {
            let word = match i.checked_sub(1).map(|j| cs[j]) {
                None | Some('_') => false,
                Some(p) if p.is_uppercase() => cs.get(i + 1).is_some_and(|n| n.is_lowercase()),
                Some(_) => true,
            };
            if word {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether a declaration holds a syntax error, which the parser has said: what else
/// is wrong with it follows from that, and is not said again (one mistake, said
/// once; docs/compiler-architecture.md, "Error reporting").
fn broken(node: &SyntaxNode) -> bool {
    node.descendants()
        .into_iter()
        .any(|n| n.kind == SyntaxKind::Error)
        || node
            .descendant_tokens()
            .iter()
            .any(|t| t.kind == SyntaxKind::ErrorToken)
}

/// A var's signature. `client`: the unit is a `client component`, whose vars
/// are each machine's own (a cue may be kept in one) [P6; tags-and-cues].
/// A var's signature. `members` are its unit's, whose code a help line reads for
/// what the var holds (P0412).
fn var_sig(
    v: ast::VarMember<'_>,
    members: &[Member<'_>],
    cx: &ItemCx<'_>,
    local_side: bool,
    diags: &mut Vec<Diagnostic>,
) -> Option<VarSig> {
    let mut sig = if broken(v.syntax()) {
        var_sig_in(v, members, cx, local_side, &mut Vec::new())
    } else {
        var_sig_in(v, members, cx, local_side, diags)
    }?;
    sig.persist |= crate::limits::kept_with_conserved(&cx.prelude.limits, sig.ty);
    Some(sig)
}

fn var_sig_in(
    v: ast::VarMember<'_>,
    members: &[Member<'_>],
    cx: &ItemCx<'_>,
    local_side: bool,
    diags: &mut Vec<Diagnostic>,
) -> Option<VarSig> {
    let name = v.name()?;
    lower_name_check(name, diags);
    mod_name_check(cx.prelude, name, diags);
    let persist = cx
        .words()
        .modifier(v.modifiers(), ModifierClass::Persist)
        .is_some();
    let replicate = cx
        .words()
        .modifier_word(ModifierClass::Replicate, "replicated");
    let audience = match cx.words().replicate(v.modifiers()) {
        None => Audience::Authority,
        Some(s) => match s.audience.as_deref() {
            None => Audience::Public,
            Some("owner") => Audience::Owner,
            // Players with a screen open on it [C4].
            Some("viewers") => Audience::Viewers,
            // Players who share a group of that kind: a group kind's unit, as
            // `player.team(Party)` names it [M6].
            Some(kind)
                if !cx.prelude.surface.groups.is_empty()
                    && cx.prelude.unit_keys.contains_key(kind) =>
            {
                let key = &cx.prelude.unit_keys[kind];
                if group_of(cx.prelude, cx.assets, key).is_none() {
                    let (word, files) = first_group(cx.prelude);
                    let file = key.split_once(':').map_or(key.as_str(), |(_, n)| n);
                    diags.push(
                        Diagnostic::error(
                            "P0406",
                            s.range,
                            format!(
                                "`{replicate}({kind})` shows a value to players who share a {word} of a kind, and `{kind}` is a {word}'s kind only where the data declares the {word} kind `{key}`"
                            ),
                        )
                        .help(format!(
                            "declare `data/{files}/{file}.ron` with `id: \"{key}\"`, or use `{replicate}`, `{replicate}(owner)` or `{replicate}(viewers)`"
                        )),
                    );
                }
                Audience::group(key)
            }
            Some(other) => {
                let word = cx.prelude.surface.group_word();
                diags.push(
                    Diagnostic::error(
                        "P0406",
                        s.range,
                        format!("`{replicate}({other})` names no audience: no {word} kind is called `{other}`"),
                    )
                    .help(format!("use `{replicate}` (everyone who can see it), `{replicate}(owner)`, `{replicate}(viewers)` (players with a screen open on it) or `{replicate}(Party)`, a {word} kind")),
                );
                Audience::Public
            }
        },
    };
    // `var hill: Zone? = none`: a name no type has may be a unit, the mod's or
    // a dependency's, on an entity the var keeps; whether there is one is checked
    // with the whole mod in view ([`needs_and_events`]) [M1].
    // It starts as `none`: a var written with another starting value names no type.
    // One written without `?` is kept as the entity, and refused there.
    let starts_none = v
        .init()
        .is_none_or(|e| matches!(e.kind(), ExprKind::Name(t) if t.text == "none"));
    let held = v
        .ty()
        .filter(|_| starts_none)
        .and_then(|t| held_unit(cx, t));
    let declared = v.ty().and_then(|t| {
        // A list has no name of its own: the whole of it is where it is written.
        let at = t.name().map_or(t.range(), |n| n.range);
        if held.is_some() {
            let kept = if t.optional() {
                Ty::opt(cx.prelude.carrier())
            } else {
                cx.prelude.carrier()
            };
            return Some((kept, at));
        }
        match cx.type_ref(t, diags) {
            // The engine keeps composites at most 8 deep [lang-core-2].
            Some(ty) if var_type_ok(ty) && composite_depth(ty) > 8 => {
                diags.push(Diagnostic::error(
                    "P0407",
                    at,
                    format!(
                        "`{}` nests {} deep, and the {} keeps at most 8: lists, maps (two each), structs and optionals count",
                        name.text,
                        cx.words().noun("host"),
                        composite_depth(ty)
                    ),
                ));
                None
            }
            Some(ty) if var_type_ok(ty) => Some((ty, at)),
            // A handle one machine made (a cue it played): a local unit's var keeps
            // one, and no other [P6; tags-and-cues].
            Some(ty) if holds_handle(ty) => {
                // A handle the host keeps for as long as it keeps saves (a world's
                // space): any unit may keep one [O8; experience-worlds].
                let lasting = lasting(cx.prelude, ty);
                if local_side || lasting == Lasting::Saved {
                    return Some((ty, at));
                }
                // A handle that lasts the session (an item's id), and the
                // authority's vars save: a reload may give the thing another [O6].
                if lasting == Lasting::Session {
                    diags.push(
                        Diagnostic::error(
                            "P0407",
                            at,
                            format!(
                                "this var can't be {}: its value lasts the session, and a reload may give the thing another",
                                a_type(cx.prelude, ty)
                            ),
                        )
                        .help(format!(
                            "pass it on as you run, to the function that needs it, or keep it in a `{} {}`'s var, which doesn't save",
                            cx.words().local_side_word(),
                            cx.words().noun("holder")
                        )),
                    );
                    return None;
                }
                diags.push(
                    Diagnostic::error(
                        "P0407",
                        at,
                        format!(
                            "this var can't be {}: its value is the machine's that made it",
                            a_type(cx.prelude, ty)
                        ),
                    )
                    .help(format!(
                        "keep it in a `{} {}`'s var, where {} plays and stops it",
                        cx.words().local_side_word(),
                        cx.words().noun("holder"),
                        cx.words().noun("local code")
                    )),
                );
                None
            }
            // A map keyed by a handle that lasts the session (an item's id): the
            // authority's unit's var can't keep one; a local unit's, which doesn't
            // save, may [O6; item-id].
            Some(ty @ Ty::Map(kv)) if lasting(cx.prelude, kv.0) == Lasting::Session => {
                if local_side {
                    return Some((ty, at));
                }
                diags.push(
                    Diagnostic::error(
                        "P0407",
                        at,
                        format!(
                            "this var can't keep a map keyed by `{}`: its keys last the session, and a reload may give the things others",
                            type_name(cx.prelude, kv.0)
                        ),
                    )
                    .help("pass each key on as you run, to the function that needs it"),
                );
                None
            }
            Some(ty) => {
                // What was found in the world is named by what it offers.
                let what = if ty.holds_a_thing() {
                    a_type(cx.prelude, ty)
                } else {
                    ty.a()
                };
                diags.push(unkept_var(cx.prelude, &name.text, ty, &what, at));
                None
            }
            None => None,
        }
    });
    // A type that was written and refused is the one mistake here.
    if v.ty().is_some() && declared.is_none() {
        return None;
    }
    // `Coins.zero`: an amount var starts with none [O7].
    if let Some((Ty::Conserved(a), _)) = declared {
        let zero = v.init().is_none_or(|e| match e.kind() {
            ExprKind::Field {
                base: Some(base),
                name: Some(n),
            } => {
                // As its type names it: bare, or by its mod (`beltworks.Coins.zero`).
                let held = match base.kind() {
                    ExprKind::Name(t) => cx.prelude.type_name_in(cx.file, &t.text),
                    ExprKind::Field {
                        base: Some(q),
                        name: Some(t),
                    } => match q.kind() {
                        ExprKind::Name(q) => {
                            cx.prelude.type_of_mod(cx.prelude.mod_id(&q.text), &t.text)
                        }
                        _ => "",
                    },
                    _ => "",
                };
                n.text == "zero" && cx.prelude.conserved_kind(held) == Some(a)
            }
            _ => false,
        });
        if !zero {
            let at = v.init().map_or(name.range, |e| e.range());
            diags.push(
                Diagnostic::error(
                    "P0701",
                    at,
                    format!(
                        "`{}` starts empty: write `{}.zero`",
                        name.text, cx.conserved[a as usize]
                    ),
                )
                .help(
                    "conserved amounts appear only through `mint`, so a var of one starts at zero",
                ),
            );
        }
        return Some(VarSig {
            name: name.text.clone(),
            name_range: name.range,
            ty: Ty::Conserved(a),
            audience,
            init: Const::Int(0),
            was: v.was().iter().map(|t| t.text.clone()).collect(),
            public: v.is_pub(),
            held: None,
            persist,
        });
    }
    let init = v
        .init()
        .and_then(|e| var_init(e, &name.text, declared.map(|d| d.0), members, cx, diags));
    let (ty, init) = match (declared, init) {
        (Some((ty, _)), Some((value, vty, range))) => match fit(value, vty, ty) {
            Some((value, _)) => (ty, value),
            None => {
                diags.push(Diagnostic::error(
                    "P0301",
                    range,
                    format!(
                        "`{}` is {}, but its starting value is {}",
                        name.text,
                        a_type(cx.prelude, ty),
                        a_type(cx.prelude, vty)
                    ),
                ));
                (ty, default_of(ty))
            }
        },
        (Some((ty, _)), None) => {
            // An enum whose cases carry values starts at its first case, when that
            // one carries nothing: no value is made up for one [A9]. Otherwise the
            // case it starts at is written out, with its values [Q45].
            if let Ty::Payload(p) = ty
                && let Some((first, values)) = p.cases.first()
                && !values.is_empty()
            {
                let empty = p.cases.iter().find(|(_, fs)| fs.is_empty());
                let ty_name = HostPrelude::bare(&p.name);
                diags.push(
                    Diagnostic::error(
                        "P0434",
                        name.range,
                        format!(
                            "`{}` would start at `{first}`, whose values nothing gives: write the case it starts at",
                            name.text
                        ),
                    )
                    .help(match empty {
                        Some((c, _)) => format!(
                            "write the case it starts at, with its values if it carries some: `var {}: {ty_name} = .{c}` or `= .{first}(…)`",
                            name.text
                        ),
                        None => format!(
                            "write the case it starts at, with its values: `var {}: {ty_name} = .{first}(…)`",
                            name.text
                        ),
                    }),
                );
                return None;
            }
            (ty, default_of(ty))
        }
        (None, Some((value, vty, range))) => {
            if vty == Ty::None {
                let held = put_in(members, &name.text, false, cx.prelude, cx.file);
                diags.push(
                    Diagnostic::error(
                        "P0412",
                        range,
                        format!(
                            "`{}` starts as `none`, so say what it holds otherwise",
                            name.text
                        ),
                    )
                    .help(match held {
                        Some(ty) => format!("give it a type: `var {}: {ty}? = none`", name.text),
                        None => format!(
                            "give it a type, `var {}: Type? = none`, with `Type` what it holds when it isn't `none`, such as `int`",
                            name.text
                        ),
                    }),
                );
                return None;
            }
            if !var_type_ok(vty) {
                diags.push(unkept_var(cx.prelude, &name.text, vty, &vty.a(), range));
                return None;
            }
            (vty, value)
        }
        (None, None) => {
            if v.init().is_none() {
                diags.push(
                    Diagnostic::error(
                        "P0408",
                        name.range,
                        format!("`{}` needs a type or a starting value", name.text),
                    )
                    .help("types are inferred from starting values: `var clicks = 0`"),
                );
            }
            return None;
        }
    };
    Some(VarSig {
        name: name.text.clone(),
        name_range: name.range,
        ty,
        audience,
        init,
        was: v.was().iter().map(|t| t.text.clone()).collect(),
        public: v.is_pub(),
        held,
        persist,
    })
}

/// The unit a var's written type names (`Zone?`): a single capitalised name
/// that is no type, no amount and no list, map or range, or a dependency's
/// unit named by its mod (`belta.Gauge?`), and its place [M1, X1].
fn held_unit(cx: &ItemCx<'_>, t: ast::TypeRef<'_>) -> Option<(String, TextRange)> {
    if t.is_map() || t.is_list() || t.range_type().is_some() {
        return None;
    }
    let n = t.name()?;
    // `belta.Gauge?`: a dependency's unit named by its mod, as the mod holds it
    // [X1; the owner's decision, 2026-12-05].
    if let Some(q) = t.qualifier() {
        let prelude = cx.prelude;
        let [id] = prelude.mods_written(&q.text)[..] else {
            return None;
        };
        let theirs = prelude
            .dep_units
            .iter()
            .any(|(m, c, _)| m == id && *c == n.text);
        return theirs.then(|| (prelude.unit_name("", Some(id), &n.text), n.range));
    }
    let capital = n
        .text
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_uppercase());
    // A type the file names under another name (`import beltworks.Speed as Pace`) is
    // that type.
    let named = cx.prelude.type_written(cx.file, t).unwrap_or(&n.text);
    (capital
        && cx.ty(&n.text).is_none()
        && cx.ty(named).is_none()
        && cx.prelude.clash(&n.text).is_none())
    .then(|| (n.text.clone(), n.range))
}

/// The types a unit var may have in this compiler.
/// A `Cue` or a `Cue?`: what client code keeps of a cue it played [tags-and-cues].
fn holds_handle(ty: Ty) -> bool {
    matches!(ty.inner().unwrap_or(ty), Ty::Host(h) if h.repr == crate::ty::Repr::Handle)
}

/// How long a handle's value lasts, as the profile's `lasting` says: one machine's
/// (a cue it played), which only that machine's client code keeps; the session's (an
/// item's id), which only a var that doesn't save keeps; or saved (a world's space),
/// which any var keeps [P6; O8, experience-worlds; O6].
fn lasting(prelude: &HostPrelude, ty: Ty) -> Lasting {
    match ty.inner().unwrap_or(ty) {
        Ty::Host(h) => prelude
            .surface
            .types
            .lasting
            .get(&prelude.type_name(h.id))
            .copied()
            .unwrap_or(Lasting::Machine),
        _ => Lasting::Machine,
    }
}

/// Whether `ty` is or holds an enum with a unique value in a case: a var keeps none,
/// since the cell a unique value is kept in is named by its place, and a case's
/// value is there only while the case is.
fn holds_unique_case(ty: Ty) -> bool {
    match ty {
        Ty::Payload(_) => ty.is_unique(),
        Ty::Opt(t) | Ty::List(t) => holds_unique_case(*t),
        Ty::Map(kv) => holds_unique_case(kv.0) || holds_unique_case(kv.1),
        Ty::Struct(s) => s.fields.iter().any(|(_, t)| holds_unique_case(*t)),
        _ => false,
    }
}

fn var_type_ok(ty: Ty) -> bool {
    match ty {
        t if holds_unique_case(t) => false,
        Ty::Int
        | Ty::Bool
        | Ty::Str
        | Ty::Text
        | Ty::Conserved(_)
        | Ty::Enum(_)
        | Ty::Float
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate
        | Ty::Moment
        | Ty::Task => true,
        t if t.is_clock() => true,
        // A map of ints to what a map's value may be [A5].
        // A map of ints, strings or players to what a map's value may be [A5;
        // rung 13].
        Ty::Map(kv) if saved_map_key_ok(kv.0) => map_value_ok(kv.1),
        // A list of what a kept list may hold [T3; lang-core-2].
        Ty::List(t) => list_item_ok(*t),
        // An enum whose cases carry values: saved and synced as its case, then that
        // case's values, as one that may be missing is [A9; the owner's decision,
        // 2026-12-05].
        Ty::Payload(p) => p
            .cases
            .iter()
            .all(|(_, fs)| fs.iter().all(|(_, f)| case_value_ok(*f))),
        // A place, or a struct of plain values, that may be missing: saved and
        // synced as an optional record [A4, F1].
        Ty::Opt(t) => match *t {
            Ty::Task | Ty::Enum(_) => true,
            // An entity that may not be there: kept by its lasting id, and found
            // again each time the unit's state is read [T6].
            t if t.is_carrier() => true,
            // A block's place too, three whole numbers [B6]. A time of day and a
            // player as plain values (below).
            Ty::Host(h) if !t.is_clock() && !t.is_narrowed() => {
                h.repr == crate::ty::Repr::Placed || h.repr.layout().is_some_and(|l| l.vector)
            }
            // An enum whose cases carry values (an `Area`): its case, then that
            // case's values, each what a saved record's field may be or a block's
            // place [B6; areas].
            Ty::Payload(p) => p
                .cases
                .iter()
                .all(|(_, fs)| fs.iter().all(|(_, f)| case_value_ok(*f))),
            // A `unique struct` isn't kept in a plain var: nothing takes it out of one,
            // so reading it would copy it. A map holds one, and `remove` takes it out
            // [A6; lang-core-4].
            // It holds what a kept list's struct may: one kept in a var is kept as
            // one in a kept list is [the audit's fixes, 2026-12-08].
            Ty::Struct(s) => !s.unique && list_item_ok(*t),
            // A plain value, text or a player that may be missing: the engine's
            // `Option` of its kind, saved and synced (dec:226-234; lang-core-1).
            Ty::Int
            | Ty::Float
            | Ty::Bool
            | Ty::Angle
            | Ty::Time
            | Ty::Distance
            | Ty::Speed
            | Ty::Acceleration
            | Ty::Spin
            | Ty::Rate
            | Ty::Moment
            | Ty::Str
            | Ty::Text => true,
            t if t.is_clock() || t.is_narrowed() => true,
            // A thing found through a trait: kept by its lasting form, `none` once
            // its entity is gone (dec:1446-1452) [C19; lang-core-2].
            Ty::Thing(_) => true,
            _ => false,
        },
        _ => false,
    }
}

/// A value a case kept in a var may carry: what a saved record's field may be, or a
/// block's place [B6; areas].
fn case_value_ok(ty: Ty) -> bool {
    record_field_ok(ty) || ty.is_whole_vector()
}

/// A value a `sync` event may carry to players' machines [C9]: what a saved
/// record's field may be, and text.
fn synced_value_ok(ty: Ty) -> bool {
    matches!(ty, Ty::Str | Ty::Text) || record_field_ok(ty)
}

/// What a map's value may be in this compiler: what a saved record's field may be,
/// a player, an item stack or an amount, or a struct of those. A unique value in a
/// map is kept in a cell of the map's own for its key; a struct holding more than
/// one keeps each in a cell for its key and field [A5, A6; lang-core-4].
fn map_value_ok(ty: Ty) -> bool {
    let field_ok = |t: Ty| match t {
        // A string, in a map's value or a record kept in one [rung 13, after stage 6].
        Ty::Conserved(_) | Ty::Str => true,
        t if t.is_narrowed() || t.is_unique_host() => true,
        // A list or a map, of what a kept list holds [lang-core-2].
        Ty::List(_) | Ty::Map(_) => list_item_ok(t),
        // A thing found through a trait: an entry whose thing is gone drops out
        // [lang-core-4].
        Ty::Thing(_) => true,
        other => record_field_ok(other),
    };
    // A struct may hold several unique values: each is kept in a cell of the entry's
    // own, named after its field [A6; lang-core-4].
    match ty {
        Ty::Struct(s) => s.fields.iter().all(|(_, f)| match f {
            Ty::Struct(_) => !f.is_unique() && record_field_ok(*f),
            other => field_ok(*other),
        }),
        other => field_ok(other),
    }
}

/// A map's key: an int, a string (`<quest>/<task>`), a player, an enum's case, a
/// team (a placed thing, by its lasting id) or a handle (an item's id, by its value)
/// [A5; rung 13; lang-core-2; O6].
pub(crate) fn map_key_ok(ty: Ty) -> bool {
    matches!(ty, Ty::Int | Ty::Str | Ty::Enum(_))
        || ty.is_a_carrier()
        || matches!(ty, Ty::Host(h) if matches!(h.repr, crate::ty::Repr::Placed | crate::ty::Repr::Handle))
}

/// What a map's keys may be, as a message lists them: ints, strings, enum cases and
/// each of the host's types [`map_key_ok`] takes, by name (Manifold's `Player`,
/// the toy's `Spot`).
pub(crate) fn map_keys_said(prelude: &HostPrelude) -> String {
    use crate::ty::Repr;
    let mut kinds: Vec<String> = vec!["ints".into(), "strings".into(), "enum cases".into()];
    kinds.extend(
        prelude
            .types
            .iter()
            .filter(|t| {
                matches!(
                    t.repr,
                    Repr::Carrier(_) | Repr::Narrowed(_) | Repr::Placed | Repr::Handle
                )
            })
            .map(|t| format!("`{}`s", t.name)),
    );
    let last = kinds.pop().unwrap_or_default();
    format!("{} or {last}", kinds.join(", "))
}

/// A key of a map a var keeps: what [`map_key_ok`] takes but a handle, which a
/// save would outlive (an item's id lasts the session) [O6].
fn saved_map_key_ok(ty: Ty) -> bool {
    map_key_ok(ty) && !matches!(ty, Ty::Host(h) if h.repr == crate::ty::Repr::Handle)
}

/// What a list kept in a var may hold [T3; lang-core-2]: what a saved record's
/// field may be, a string or text, a player, an entity (one that is gone drops out
/// of the list), a struct of those, one that may be missing, or a list of those.
/// Nothing unique: a list's items are copied.
fn list_item_ok(ty: Ty) -> bool {
    match ty {
        // A thing, as an entity, drops out of the list when its entity is gone
        // [C19; lang-core-2].
        Ty::Str | Ty::Text | Ty::Thing(_) => true,
        t if t.is_a_carrier() => true,
        Ty::List(t) => list_item_ok(*t),
        // A map of what a kept list may hold [A5; lang-core-2].
        Ty::Map(kv) => saved_map_key_ok(kv.0) && !kv.1.is_unique() && list_item_ok(kv.1),
        Ty::Struct(s) => s.fields.iter().all(|(_, f)| match f {
            Ty::Str | Ty::Text => true,
            t if t.is_narrowed() => true,
            Ty::List(t) => list_item_ok(**t),
            Ty::Map(_) => list_item_ok(*f),
            other => record_field_ok(*other),
        }),
        Ty::Opt(t) => !matches!(*t, Ty::Opt(_)) && list_item_ok(*t),
        other => record_field_ok(other),
    }
}

/// The struct field that keeps a var of type `ty` from being kept, where one does:
/// the struct, the field's name and its type. A list, a map's value and an optional
/// are looked into for their struct, and a field's own struct before the field.
fn unkept_field(ty: Ty) -> Option<(Ty, String, Ty)> {
    match ty {
        Ty::List(t) | Ty::Opt(t) => unkept_field(*t),
        Ty::Map(kv) => unkept_field(kv.1),
        Ty::Struct(s) => s.fields.iter().find_map(|(name, f)| {
            unkept_field(*f).or_else(|| (!kept_struct_field(*f)).then(|| (ty, name.clone(), *f)))
        }),
        _ => None,
    }
}

/// Whether a struct's field may hold `f` where the struct is kept in a var: in a
/// kept list's struct ([`list_item_ok`]) or a map's ([`map_value_ok`]).
fn kept_struct_field(f: Ty) -> bool {
    match f {
        Ty::Str | Ty::Text | Ty::Conserved(_) | Ty::Thing(_) => true,
        t if t.is_narrowed() || t.is_unique_host() => true,
        Ty::List(_) | Ty::Map(_) => list_item_ok(f),
        other => record_field_ok(other),
    }
}

/// P0407 for a var of type `ty` no var keeps in this compiler: what `var` is
/// called `what`, and, where a struct's field or an optional list or map is the
/// reason, which it is and what to write instead: an optional list's `none` is an
/// empty list (`items: [int] = []`), as an optional map's is `[:]`.
fn unkept_var(prelude: &HostPrelude, var: &str, ty: Ty, what: &str, at: TextRange) -> Diagnostic {
    // An empty list for a missing one, an empty map for a missing map.
    let instead = |name: &str, t: Ty| match t {
        Ty::Opt(inner) if matches!(*inner, Ty::List(_)) => Some(format!(
            "write `{name}: {} = []`: an empty list stands for none",
            type_name(prelude, *inner)
        )),
        Ty::Opt(inner) if matches!(*inner, Ty::Map(_)) => Some(format!(
            "write `{name}: {} = [:]`: an empty map stands for none",
            type_name(prelude, *inner)
        )),
        _ => None,
    };
    let (message, help) = match unkept_field(ty) {
        Some((s, field, f)) => (
            format!(
                "this var can't be {what} in this compiler yet: `{}`'s `{field}` is `{}`, which a struct kept in a var can't hold",
                type_name(prelude, s),
                type_name(prelude, f)
            ),
            instead(&field, f),
        ),
        None => (
            format!("this var can't be {what} in this compiler yet"),
            instead(&format!("var {var}"), ty),
        ),
    };
    let d = Diagnostic::error("P0407", at, message);
    match help {
        Some(h) => d.help(h),
        None => d,
    }
}

/// How deep a var of type `ty` nests the engine's composites (lists, options,
/// records and enums; a map is a list of records): the engine keeps at most 8
/// (`MAX_COMPOSITE_DEPTH`) [lang-core-2].
pub fn composite_depth(ty: Ty) -> usize {
    match ty {
        Ty::List(t) => 1 + composite_depth(*t),
        Ty::Map(kv) => 2 + composite_depth(kv.0).max(composite_depth(kv.1)),
        Ty::Struct(s) => {
            1 + s
                .fields
                .iter()
                .map(|(_, f)| composite_depth(*f))
                .max()
                .unwrap_or(0)
        }
        Ty::Payload(p) => {
            1 + p
                .cases
                .iter()
                .flat_map(|(_, fs)| fs.iter().map(|(_, f)| composite_depth(*f)))
                .max()
                .unwrap_or(0)
        }
        Ty::Opt(t) if t.has_niche() && !matches!(*t, Ty::Enum(_)) => composite_depth(*t),
        Ty::Opt(t) => 1 + composite_depth(*t),
        Ty::Enum(_) => 1,
        t if t.is_narrowed() => 1,
        // A vector or a unique value of the host's layouts: a record.
        Ty::Host(h) if h.repr.layout().is_some_and(|l| l.vector || l.unique) => 1,
        _ => 0,
    }
}

/// A type a saved record's field may have: plain numbers, bools, enum cases and
/// places.
fn record_field_ok(ty: Ty) -> bool {
    match ty {
        Ty::Int
        | Ty::Bool
        | Ty::Enum(_)
        | Ty::Float
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate
        | Ty::Moment => true,
        t if t.is_clock() || t.is_float_vector() => true,
        Ty::Struct(s) => s.fields.iter().all(|(_, f)| record_field_ok(*f)),
        // A thing a kept record holds may be missing: it reads `none` once its entity
        // is gone [lang-core-4, PROVISIONAL]. Every type has an optional, so a field
        // of a plain value or a struct of them may be missing too, one level deep
        // [decisions: "Every type has an optional"; the audit's fixes, 2026-12-08].
        Ty::Opt(t) => {
            matches!(*t, Ty::Thing(_)) || (!matches!(*t, Ty::Opt(_)) && record_field_ok(*t))
        }
        _ => false,
    }
}

/// A var's starting value, written out (see [`written`]). With no type written, a
/// bare `.case` can't say which enum the var is [M5].
fn var_init(
    e: ast::Expr<'_>,
    var: &str,
    want: Option<Ty>,
    members: &[Member<'_>],
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<(Const, Ty, TextRange)> {
    // A list kept in a var starts as a list written out of values [T3; lang-core-2].
    // `[]` for an optional list (`[Player]?`) is a list of its items. A var that holds one
    // is refused (P0407) until one can be saved; this keeps its `[]` from a second error.
    if let ExprKind::List(items) = e.kind() {
        let mut item = want.map(|t| t.inner().unwrap_or(t)).and_then(Ty::item);
        let mut out = Vec::new();
        for x in items {
            match written(x, item, cx.prelude, cx.file, diags) {
                Written::Value(c, ty, range) => {
                    let to = *item.get_or_insert(ty);
                    match fit(c, ty, to) {
                        Some((c, _)) => out.push(c),
                        None => {
                            diags.push(Diagnostic::error(
                                "P0301",
                                range,
                                format!(
                                    "`{var}` holds {}, and this is {}",
                                    a_type(cx.prelude, to),
                                    a_type(cx.prelude, ty)
                                ),
                            ));
                            return None;
                        }
                    }
                }
                Written::Reported => return None,
                _ => {
                    diags.push(
                        Diagnostic::error(
                            "P0409",
                            x.range(),
                            "a list's starting items must be written out: numbers, strings, bools or enum cases",
                        )
                        .help(format!(
                            "leave it out here, and add it in `on start`: `{var}.add({})`",
                            x.0.text().trim()
                        )),
                    );
                    return None;
                }
            }
        }
        let Some(item) = item else {
            let held = put_in(members, var, true, cx.prelude, cx.file);
            diags.push(
                Diagnostic::error(
                    "P0412",
                    e.range(),
                    format!("`{var}` starts empty, so say what it holds"),
                )
                .help(match held {
                    Some(ty) => format!("give it a type: `var {var}: [{ty}] = []`"),
                    None => format!(
                        "give it a type, `var {var}: [Type] = []`, with `Type` what each item is, such as `string`"
                    ),
                }),
            );
            return None;
        };
        return Some((Const::List(out), Ty::list(item), e.range()));
    }
    match written(e, want, cx.prelude, cx.file, diags) {
        Written::Value(c, ty, range) => Some((c, ty, range)),
        Written::Reported => None,
        Written::BareCase(case, case_range) => {
            // The enum that has the case is the one meant: the help names it.
            let owner = cx.prelude.enums.iter().find(|en| en.cases.contains(&case));
            let Some(en) = owner else {
                diags.push(bare_case(cx.prelude, &case, case_range));
                return None;
            };
            let full = format!("{}.{}", en.name, case);
            let at = en.cases.iter().position(|c| *c == case).unwrap_or(0);
            let other = en
                .cases
                .get(at + 1)
                .or_else(|| en.cases.first())
                .cloned()
                .unwrap_or_default();
            diags.push(
                Diagnostic::error(
                    "P0209",
                    case_range,
                    format!("`.{case}` doesn't say which enum it comes from"),
                )
                .help(format!(
                    "name the enum in a starting value, `{full}`; after that, `{var} = .{other}` is enough"
                ))
                .fix(format!("Write {full}"), e.range(), full.clone()),
            );
            None
        }
        Written::Not => {
            let value = e.0.text().trim().to_string();
            // A struct built by a call has no value written out: it starts as
            // `none`, with its type written.
            let built = match (want, e.kind()) {
                (Some(Ty::Struct(s)), _) => Some(s.name.clone()),
                (
                    _,
                    ExprKind::Call {
                        callee: Some(c), ..
                    },
                ) => match c.kind() {
                    ExprKind::Name(n) if matches!(cx.prelude.ty(&n.text), Some(Ty::Struct(_))) => {
                        Some(n.text.clone())
                    }
                    _ => None,
                },
                _ => None,
            };
            let help = match built {
                Some(s) => format!(
                    "start it as `none`, `var {var}: {s}? = none`, and set it in `on start`: `{var} = {value}`"
                ),
                None => format!(
                    "start it at a plain value, and set it in `on start`: `{var} = {value}`"
                ),
            };
            diags.push(
                Diagnostic::error(
                    "P0409",
                    e.range(),
                    format!(
                        "`{var}` must start at a value written out, such as a number, a string, `true`, `[]` or `none`"
                    ),
                )
                .help(help),
            );
            None
        }
    }
}

/// What the unit's code puts in the var `var` (`best = 3`), or adds to it when
/// `list` (`items.add("rope")`), when that is a value written out: its type's
/// name, for P0412's help.
fn put_in(
    members: &[Member<'_>],
    var: &str,
    list: bool,
    prelude: &HostPrelude,
    file: &str,
) -> Option<String> {
    let is_var = |e: Option<ast::Expr<'_>>| matches!(e.map(|e| e.kind()), Some(ExprKind::Name(n)) if n.text == var);
    for m in members {
        let node = match m {
            Member::Handler(h) => h.syntax(),
            Member::Fn(f) => f.syntax(),
            _ => continue,
        };
        for n in node.descendants() {
            let value = if list {
                let Some(e) = ast::Expr::cast(n) else {
                    continue;
                };
                match e.kind() {
                    ExprKind::Call {
                        callee: Some(c),
                        args,
                    } => match c.kind() {
                        ExprKind::Field {
                            base,
                            name: Some(f),
                        } if f.text == "add" && is_var(base) => {
                            args.first().and_then(|a| a.value())
                        }
                        _ => None,
                    },
                    _ => None,
                }
            } else {
                let Some(a) = ast::AssignStmt::cast(n) else {
                    continue;
                };
                if !is_var(a.place()) || a.op().is_none_or(|o| o.text != "=") {
                    continue;
                }
                a.value()
            };
            let Some(value) = value else { continue };
            if let Written::Value(_, ty, _) = written(value, None, prelude, file, &mut Vec::new())
                && ty != Ty::None
            {
                return Some(type_name(prelude, ty));
            }
        }
    }
    None
}

/// P0209 for a bare `.case` where nothing says its enum: the help names the enums
/// that have the case.
pub(crate) fn bare_case(prelude: &HostPrelude, case: &str, at: TextRange) -> Diagnostic {
    let owners: Vec<String> = prelude
        .enums
        .iter()
        .filter(|en| en.cases.iter().any(|c| c == case))
        .map(|en| format!("`{}.{case}`", en.name))
        .collect();
    let help = match owners.as_slice() {
        [] => format!("write the enum's name before it: `Name.{case}`"),
        [one] => format!("write the enum's name before it: {one}"),
        many => format!("write the enum's name before it: {}", many.join(" or ")),
    };
    Diagnostic::error(
        "P0209",
        at,
        format!("`.{case}` doesn't say which enum it comes from"),
    )
    .help(help)
}

/// What a value written in a declaration is: a var's start, a setting's or a
/// field's default.
pub(crate) enum Written {
    /// A constant: its value, its own type and where it is written.
    Value(Const, Ty, TextRange),
    /// A bare `.case` where no enum is wanted: the case and its range.
    BareCase(String, TextRange),
    /// Not a value written out.
    Not,
    /// A mistake in it, already reported.
    Reported,
}

/// The constant `e` writes out: a literal, a number or quantity with `-` before it,
/// `none`, an enum case named in full (`Phase.waiting`), or a bare `.case` of the
/// enum `want` names. Every declaration that takes a written value reads it here,
/// so they all take the same values; [`fit`] then makes it the declared type's.
pub(crate) fn written(
    e: ast::Expr<'_>,
    want: Option<Ty>,
    prelude: &HostPrelude,
    file: &str,
    diags: &mut Vec<Diagnostic>,
) -> Written {
    let unknown_case = |en: &str, cases: &[String], case: &SyntaxToken| {
        let mut d = Diagnostic::error(
            "P0207",
            case.range,
            format!("`{en}` has no case `{}`", case.text),
        );
        if let Some(c) = closest(&case.text, cases.iter().map(String::as_str)) {
            d = d.help(format!("did you mean `{c}`?")).fix(
                format!("change it to `{c}`"),
                case.range,
                c.to_string(),
            );
        }
        d
    };
    match e.kind() {
        ExprKind::Paren(Some(inner)) => written(inner, want, prelude, file, diags),
        ExprKind::Literal(t) if t.kind == SyntaxKind::Asset => Written::Not,
        ExprKind::Literal(t) if !fixed_text(t, diags) => Written::Reported,
        // Text with `{…}` written here: nothing fills them in (P0479).
        ExprKind::Text(lit) => {
            fixed_text(&lit.token(), diags);
            Written::Reported
        }
        ExprKind::Literal(t) => {
            let before = diags.len();
            match literal(t, prelude, diags) {
                Some((c, ty)) => Written::Value(c, ty, e.range()),
                None if diags.len() > before => Written::Reported,
                None => Written::Not,
            }
        }
        ExprKind::Prefix {
            op,
            operand: Some(inner),
        } if op.text == "-" => {
            // A whole number with its sign: the smallest int's digits alone are too
            // big for an int.
            if let ExprKind::Literal(t) = inner.kind()
                && t.kind == SyntaxKind::Int
            {
                let digits: String = t.text.chars().filter(|c| *c != '_').collect();
                return match format!("-{digits}").parse::<i64>() {
                    Ok(n) => Written::Value(Const::Int(n), Ty::Int, e.range()),
                    Err(_) => {
                        diags.push(Diagnostic::error(
                            "P0302",
                            e.range(),
                            format!("`-{}` is too small for an int", t.text),
                        ));
                        Written::Reported
                    }
                };
            }
            match written(inner, want, prelude, file, diags) {
                Written::Value(Const::Float(b), ty, _) => {
                    Written::Value(Const::float(-f64::from_bits(b)), ty, e.range())
                }
                Written::Value(Const::Int(n), ty, _) => match n.checked_neg() {
                    Some(n) => Written::Value(Const::Int(n), ty, e.range()),
                    None => Written::Not,
                },
                Written::Value(..) | Written::BareCase(..) => Written::Not,
                other => other,
            }
        }
        ExprKind::Name(t) if t.text == "none" => Written::Value(Const::None, Ty::None, t.range),
        // `[:]`: an empty map, of the type the declaration writes [A5].
        ExprKind::Map(entries) if entries.is_empty() => match want {
            Some(ty @ Ty::Map(_)) => Written::Value(Const::Empty, ty, e.range()),
            // The type's own error is said already.
            Some(ty) if ty.is_error() => Written::Reported,
            _ => {
                diags.push(
                    Diagnostic::error(
                        "P0920",
                        e.range(),
                        "`[:]` is an empty map: write the var's type, so it says what it maps",
                    )
                    .help("`var listings: [int: Listing] = [:]`"),
                );
                Written::Reported
            }
        },
        ExprKind::Map(_) => {
            diags.push(
                Diagnostic::error(
                    "P0920",
                    e.range(),
                    "a map starts empty in this compiler: `[:]`",
                )
                .help("put the entries in from code: `listings[1] = …`"),
            );
            Written::Reported
        }
        // `Axis.yaw`: a case named in full.
        ExprKind::Field {
            base: Some(base),
            name: Some(case),
        } => {
            let (en, found) = match enum_named(base, prelude, file, diags) {
                Ok(found) => found,
                Err(w) => return w,
            };
            match found {
                Some(Ty::Enum(id)) => {
                    let cases = &prelude.enums[id as usize].cases;
                    match cases.iter().position(|c| *c == case.text) {
                        Some(i) => {
                            Written::Value(Const::Enum(id, i as u16), Ty::Enum(id), e.range())
                        }
                        None => {
                            diags.push(unknown_case(&en.text, cases, case));
                            Written::Reported
                        }
                    }
                }
                Some(ty @ Ty::Payload(p)) => match p.case(&case.text) {
                    Some(i) if p.cases[i].1.is_empty() => {
                        Written::Value(Const::Case(i as u16, Vec::new()), ty, e.range())
                    }
                    _ => Written::Not,
                },
                _ => Written::Not,
            }
        }
        // `Phase.running(3)`, `.running(3, at: …)`: a case with its values written
        // out [A3; Q45, the owner's decision, 2026-12-05].
        ExprKind::Call {
            callee: Some(callee),
            args,
        } => written_case(callee, &args, e.range(), want, prelude, file, diags),
        ExprKind::DotCase(Some(case)) => match want.map(|t| t.inner().unwrap_or(t)) {
            Some(Ty::Enum(id)) => {
                let en = &prelude.enums[id as usize];
                match en.cases.iter().position(|c| *c == case.text) {
                    Some(i) => Written::Value(Const::Enum(id, i as u16), Ty::Enum(id), e.range()),
                    None => {
                        diags.push(unknown_case(&en.name, &en.cases, case));
                        Written::Reported
                    }
                }
            }
            Some(ty @ Ty::Payload(p)) => match p.case(&case.text) {
                Some(i) if p.cases[i].1.is_empty() => {
                    Written::Value(Const::Case(i as u16, Vec::new()), ty, e.range())
                }
                _ => Written::Not,
            },
            _ => Written::BareCase(case.text.clone(), case.range),
        },
        _ => Written::Not,
    }
}

/// The type an enum's name written before a case names: `Style`, `engine.Style` or
/// `beltworks.Speed`, the enum named bare or by its mod [X1; the owner's decision,
/// 2026-12-04]: its name, and its type when there is one. `Err` is what the value
/// written is when it names none. A bare name is what file `file` means by it.
fn enum_named<'a>(
    base: ast::Expr<'a>,
    prelude: &HostPrelude,
    file: &str,
    diags: &mut Vec<Diagnostic>,
) -> Result<(&'a SyntaxToken, Option<Ty>), Written> {
    match base.kind() {
        ExprKind::Name(en) => Ok((en, prelude.ty(prelude.type_name_in(file, &en.text)))),
        ExprKind::Field {
            base: Some(q),
            name: Some(en),
        } => {
            let ExprKind::Name(q) = q.kind() else {
                return Err(Written::Not);
            };
            if q.text == prelude.host_qualifier() && prelude.mods_written(&q.text).is_empty() {
                Ok((en, prelude.host_ty(&en.text)))
            } else {
                match prelude.mod_named(q) {
                    Ok(id) => {
                        let held = prelude.type_of_mod(id, &en.text);
                        Ok((en, prelude.ty(held).filter(|_| prelude.mod_of(held) == id)))
                    }
                    Err(d) => {
                        diags.push(*d);
                        Err(Written::Reported)
                    }
                }
            }
        }
        _ => Err(Written::Not),
    }
}

/// A case of an enum whose cases carry values, written with its values
/// (`Phase.running(3, at: Vec3(x: 0m, y: 2m, z: 0m))`, or `.running(3)` where the
/// enum is wanted): the first value bare or labelled, the rest labelled, each a
/// value written out, and one left out at the default its case gives it [A3, H4].
/// A var starts there, saved and synced as that case and its values [Q45; the
/// owner's decision, 2026-12-05].
fn written_case(
    callee: ast::Expr<'_>,
    args: &[ast::Arg<'_>],
    range: TextRange,
    want: Option<Ty>,
    prelude: &HostPrelude,
    file: &str,
    diags: &mut Vec<Diagnostic>,
) -> Written {
    let (ty, case) = match callee.kind() {
        ExprKind::DotCase(Some(case)) => match want.map(|t| t.inner().unwrap_or(t)) {
            Some(ty @ Ty::Payload(_)) => (ty, case),
            _ => return Written::Not,
        },
        ExprKind::Field {
            base: Some(base),
            name: Some(case),
        } => match enum_named(base, prelude, file, diags) {
            Ok((_, Some(ty @ Ty::Payload(_)))) => (ty, case),
            Ok(_) => return Written::Not,
            Err(w) => return w,
        },
        _ => return Written::Not,
    };
    let Ty::Payload(p) = ty else {
        return Written::Not;
    };
    let Some(i) = p.case(&case.text) else {
        let mut d = Diagnostic::error(
            "P0207",
            case.range,
            format!("`{}` has no case `{}`", p.name, case.text),
        );
        if let Some(c) = closest(&case.text, p.cases.iter().map(|(c, _)| c.as_str())) {
            d = d.help(format!("did you mean `{c}`?")).fix(
                format!("change it to `{c}`"),
                case.range,
                c.to_string(),
            );
        }
        diags.push(d);
        return Written::Reported;
    };
    let fields = &p.cases[i].1;
    let defaults = prelude.case_defaults(ty, i);
    let mut given: Vec<Option<Const>> = vec![None; fields.len()];
    let mut ok = true;
    for (k, a) in args.iter().enumerate() {
        // The first by its place when it has no label; the rest by their labels.
        let at = match a.label() {
            Some(l) => match fields.iter().position(|(f, _)| *f == l.text) {
                Some(at) => at,
                None => {
                    let mut d = Diagnostic::error(
                        "P0316",
                        l.range,
                        format!("`.{}` has no value `{}`", case.text, l.text),
                    );
                    if let Some(c) = closest(&l.text, fields.iter().map(|(f, _)| f.as_str())) {
                        d = d.help(format!("did you mean `{c}`?"));
                    }
                    diags.push(d);
                    ok = false;
                    continue;
                }
            },
            None if k == 0 => 0,
            None => {
                diags.push(
                    Diagnostic::error(
                        "P0315",
                        a.range(),
                        "after the first, each value says which it is",
                    )
                    .help(match fields.get(k) {
                        Some((f, _)) => format!("write `{f}: …`"),
                        None => format!("`.{}` carries {} values", case.text, fields.len()),
                    }),
                );
                ok = false;
                continue;
            }
        };
        let Some((field, fty)) = fields.get(at) else {
            diags.push(Diagnostic::error(
                "P0316",
                a.range(),
                format!("`.{}` carries no values", case.text),
            ));
            ok = false;
            continue;
        };
        if given[at].is_some() {
            diags.push(Diagnostic::error(
                "P0432",
                a.range(),
                format!("`{field}` is given twice"),
            ));
            ok = false;
            continue;
        }
        let Some(v) = a.value() else {
            ok = false;
            continue;
        };
        match case_value_written(v, *fty, field, prelude, file, diags) {
            Some(c) => given[at] = Some(c),
            None => ok = false,
        }
    }
    if !ok {
        return Written::Reported;
    }
    let mut values = Vec::with_capacity(fields.len());
    for (k, c) in given.into_iter().enumerate() {
        match c.or_else(|| defaults.get(k).cloned().flatten()) {
            Some(c) => values.push(c),
            None => {
                diags.push(
                    Diagnostic::error(
                        "P0433",
                        range,
                        format!("this `.{}` needs its `{}`", case.text, fields[k].0),
                    )
                    .help("a case written out gives each value it carries"),
                );
                return Written::Reported;
            }
        }
    }
    Written::Value(Const::Case(i as u16, values), ty, range)
}

/// One value a case written out carries, as a value of `want`: a value written out
/// ([`written`]), or a place as `Vec3(x: 0m, y: 2m, z: 0m)`, every axis labelled
/// [Q45].
fn case_value_written(
    v: ast::Expr<'_>,
    want: Ty,
    field: &str,
    prelude: &HostPrelude,
    file: &str,
    diags: &mut Vec<Diagnostic>,
) -> Option<Const> {
    if want.is_float_vector()
        && let ExprKind::Call {
            callee: Some(c),
            args,
        } = v.kind()
        && matches!(c.kind(), ExprKind::Name(t) if prelude.host_ty(&t.text) == Some(want))
    {
        let mut axes: [Option<Const>; 3] = [None, None, None];
        for a in &args {
            let at = a
                .label()
                .and_then(|l| PLACE_AXES.iter().position(|x| *x == l.text));
            let (Some(at), Some(x)) = (at, a.value()) else {
                diags.push(
                    Diagnostic::error(
                        "P0430",
                        a.range(),
                        "each value of a `Vec3` says which axis it is",
                    )
                    .help("write `x: 1m`, `y: 1m` or `z: 1m`"),
                );
                return None;
            };
            axes[at] = Some(case_value_written(
                x,
                Ty::Distance,
                PLACE_AXES[at],
                prelude,
                file,
                diags,
            )?);
        }
        let mut out = Vec::with_capacity(3);
        for (axis, c) in PLACE_AXES.iter().zip(axes) {
            let Some(c) = c else {
                diags.push(Diagnostic::error(
                    "P0433",
                    v.range(),
                    format!("this `Vec3` needs its `{axis}`"),
                ));
                return None;
            };
            out.push(c);
        }
        return Some(Const::Struct(out));
    }
    match written(v, Some(want), prelude, file, diags) {
        Written::Value(c, vty, range) => match fit(c, vty, want) {
            Some((c, _)) => Some(c),
            None => {
                diags.push(Diagnostic::error(
                    "P0301",
                    range,
                    format!(
                        "`{field}` is {}, and this is {}",
                        a_type(prelude, want),
                        a_type(prelude, vty)
                    ),
                ));
                None
            }
        },
        Written::Reported => None,
        Written::BareCase(case, range) => {
            diags.push(bare_case(prelude, &case, range));
            None
        }
        Written::Not => {
            diags.push(
                Diagnostic::error(
                    "P0409",
                    v.range(),
                    format!("`{field}` is a value written out here"),
                )
                .help("write the value itself: a number with its unit, a bool, an enum case or a string"),
            );
            None
        }
    }
}

/// A written constant `c` of type `ty` as a value of the declared type `want`, when
/// it is one: itself, a bare `0` for any quantity and a whole number for a float
/// (as in a body [D18, call G]), a string literal for text, `none` or a value for a
/// `T?`.
pub(crate) fn fit(c: Const, ty: Ty, want: Ty) -> Option<(Const, Ty)> {
    if want.is_error() || ty.is_error() {
        return Some((c, want));
    }
    let inner = want.inner().unwrap_or(want);
    match (&c, ty) {
        (Const::None, _) => matches!(want, Ty::Opt(_)).then_some((c, want)),
        (Const::Int(0), Ty::Int) if inner.is_floating() => Some((Const::float(0.0), want)),
        (Const::Int(n), Ty::Int) if inner == Ty::Float => Some((Const::float(*n as f64), want)),
        (Const::Str(_), Ty::Str) if inner == Ty::Text => Some((c, want)),
        _ if ty == inner => Some((c, want)),
        _ => None,
    }
}

/// A type with its article and the prelude's names, for messages: "an int", "a
/// Phase".
pub fn a_type(prelude: &HostPrelude, ty: Ty) -> String {
    match ty {
        Ty::None => "`none`".into(),
        Ty::Unit => "nothing".into(),
        _ => {
            let name = type_name(prelude, ty);
            let vowel = name
                .chars()
                .next()
                .is_some_and(|c| "aeiouAEIOU".contains(c));
            format!("{} {name}", if vowel { "an" } else { "a" })
        }
    }
}

/// What a var of type `ty` starts as when no starting value is written.
fn default_of(ty: Ty) -> Const {
    match ty {
        Ty::Opt(_) => Const::None,
        Ty::Map(_) => Const::Empty,
        Ty::List(_) => Const::List(Vec::new()),
        Ty::Bool => Const::Bool(false),
        Ty::Str | Ty::Text => Const::Str(String::new()),
        t if t.is_floating() => Const::float(0.0),
        // An enum's first case.
        Ty::Enum(id) => Const::Enum(id, 0),
        // The first case of an enum whose cases carry values, when it carries none
        // (the var's check says so otherwise) [A9].
        Ty::Payload(_) => Const::Case(0, Vec::new()),
        _ => Const::Int(0),
    }
}

/// A setting's tooltip: the comment at the end of its own line [E6].
///
/// The setting's node takes its line end with it, and the comment before that line
/// end is in the node: the first comment after the setting's last word. (Reading
/// "the rest of the line after the node" read the next line, so every tooltip was
/// missing or the next member's.) A setting that ends its file has no line end to
/// take: there the comment is what follows the node on its line.
fn tooltip(src: &str, node: &SyntaxNode) -> Option<String> {
    let said = |comment: &str| {
        let text = comment.trim_start_matches('/').trim();
        (!text.is_empty()).then(|| text.to_string())
    };
    let tokens = node.descendant_tokens();
    let last_word = tokens
        .iter()
        .rposition(|t| !t.kind.is_trivia() && t.kind != SyntaxKind::Newline && t.text != ";")?;
    if let Some(c) = tokens[last_word + 1..]
        .iter()
        .find(|t| t.kind == SyntaxKind::Comment)
    {
        return said(&c.text);
    }
    if tokens[last_word + 1..]
        .iter()
        .any(|t| t.kind == SyntaxKind::Newline || t.text == ";")
    {
        return None;
    }
    let rest = src.get(node.range.end as usize..)?.lines().next()?.trim();
    rest.starts_with("//").then(|| said(rest)).flatten()
}

/// A list setting's type: a list of assets, numbers or enum cases, each written
/// out (rung 12, decided A, 2026-11-16). A list of placed things or entities is
/// refused with words.
fn list_setting_type(
    t: ast::TypeRef<'_>,
    setting: &str,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<Ty> {
    let ty = cx.type_ref(t, diags)?;
    let Ty::List(item) = ty else { return Some(ty) };
    if list_item_written(*item) {
        return Some(ty);
    }
    diags.push(list_setting_refused(
        t.range(),
        *item,
        Some(setting),
        cx.prelude,
    ));
    None
}

/// P0418 for a list setting of items it can't hold: a `let`'s list holds numbers,
/// bools, enum cases and assets, and the help says where the rest go.
fn list_setting_refused(
    at: TextRange,
    held: Ty,
    setting: Option<&str>,
    prelude: &HostPrelude,
) -> Diagnostic {
    let named = |s: &str| setting.map_or_else(|| s.to_string(), |n| format!("`{n}`"));
    let help = if held == Ty::Str {
        match setting {
            Some(n) => format!(
                "keep the list in a `var` instead, which can start with strings: `var {n} = […]`"
            ),
            None => "keep the list in a `var` instead, which can start with strings".to_string(),
        }
    } else if held.is_carrier() || matches!(held, Ty::Thing(_)) {
        "a list of placed things or entities can't be a setting yet: use a setting for each"
            .to_string()
    } else {
        format!(
            "keep {} in a `var` that starts empty, and add the items in `on start`",
            named("the list")
        )
    };
    Diagnostic::error(
        "P0418",
        at,
        format!(
            "a list in a `let` holds only numbers, bools, enum cases and assets (`@…`), and this one holds {}",
            plural(prelude, held)
        ),
    )
    .help(help)
}

/// A type said of many values: "strings", "`Pet`s".
fn plural(prelude: &HostPrelude, ty: Ty) -> String {
    match ty {
        Ty::Str => "strings".to_string(),
        _ => format!("`{}`s", type_name(prelude, ty)),
    }
}

/// Whether a list setting's items can be written out: an asset, a number (with
/// its unit), a bool or an enum case.
pub(crate) fn list_item_written(item: Ty) -> bool {
    matches!(
        item,
        Ty::Int
            | Ty::Float
            | Ty::Bool
            | Ty::Enum(_)
            | Ty::Angle
            | Ty::Time
            | Ty::Distance
            | Ty::Speed
            | Ty::Acceleration
            | Ty::Spin
            | Ty::Rate
    ) || matches!(item, Ty::Host(h) if h.repr == crate::ty::Repr::Asset)
}

/// `[@base:diamond, @base:glass_bead]` as a setting's default: each item a value
/// written out, all of one type (the declared item type, else the first's).
fn list_value(
    e: ast::Expr<'_>,
    items: Vec<ast::Expr<'_>>,
    want: Option<Ty>,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<(Const, Ty, bool)> {
    let mut item_ty = match want {
        Some(Ty::List(t)) => Some(*t),
        _ => None,
    };
    if items.is_empty() && item_ty.is_none() {
        diags.push(
            Diagnostic::error("P0418", e.range(), "an empty list says what it holds")
                .help("write its type: `let liked: [Item] = []`"),
        );
        return None;
    }
    let mut out = Vec::with_capacity(items.len());
    let mut ok = true;
    for item in items {
        let Some((c, ty, _)) = setting_value(item, item_ty, cx, diags) else {
            ok = false;
            continue;
        };
        let want_element = *item_ty.get_or_insert(ty);
        match fit(c, ty, want_element) {
            Some((c, _)) => out.push(c),
            None => {
                diags.push(Diagnostic::error(
                    "P0301",
                    item.range(),
                    format!(
                        "this list holds {}, and this is {}",
                        a_type(cx.prelude, want_element),
                        a_type(cx.prelude, ty)
                    ),
                ));
                ok = false;
            }
        }
    }
    let item_ty = item_ty?;
    if !list_item_written(item_ty) {
        diags.push(list_setting_refused(e.range(), item_ty, None, cx.prelude));
        return None;
    }
    ok.then(|| (Const::List(out), Ty::list(item_ty), false))
}

fn setting_sig(
    s: ast::SettingMember<'_>,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<SettingSig> {
    if broken(s.syntax()) {
        return setting_sig_in(s, cx, &mut Vec::new());
    }
    setting_sig_in(s, cx, diags)
}

fn setting_sig_in(
    s: ast::SettingMember<'_>,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<SettingSig> {
    let name = s.name()?;
    lower_name_check(name, diags);
    mod_name_check(cx.prelude, name, diags);
    let mut named: Option<(String, TextRange)> = None;
    let mut range: Option<SettingRange> = None;
    let declared = s.ty().and_then(|t| {
        // `let density: 0.0..0.2 = 0.02`: a slider's ends, `0..100 step 5` its
        // notches [E6].
        if let Some(r) = t.range_type() {
            let (read, ty) = range_type(r, cx, diags)?;
            range = Some(read);
            return Some(ty);
        }
        // `let liked: [Item] = […]`: a list of written-out values [T3].
        if t.is_list() {
            return list_setting_type(t, &name.text, cx, diags);
        }
        let tn = t.name()?;
        match cx.prelude.ty(&tn.text) {
            // `let shared_by: TeamKind? = Party`: a setting that may be `none`, for a
            // value written out (a number, an asset, an enum case) [rung 13].
            Some(ty)
                if t.optional()
                    && !matches!(ty, Ty::Host(h) if h.repr != crate::ty::Repr::Asset)
                    && !matches!(ty, Ty::Struct(_)) =>
            {
                Some(Ty::opt(ty))
            }
            Some(ty) => {
                if t.optional() {
                    diags.push(
                        Diagnostic::error(
                            "P0414",
                            t.range(),
                            "a setting that may be `none` holds a value written out in this compiler",
                        )
                        .help(format!(
                            "leave out the `?`: `{}` then always has a value",
                            name.text
                        )),
                    );
                }
                if matches!(ty, Ty::Host(h) if h.repr == crate::ty::Repr::Placed) {
                    named = Some((tn.text.clone(), tn.range));
                }
                Some(ty)
            }
            // A name that is no type may be one of the mod's units: a placed
            // thing that carries it (`let lever: Button`) [M1]. Whether there is
            // such a unit is checked with the whole mod in view. One that may
            // be `none` is refused as a host's placed thing is (`let hill: Zone?`,
            // base-logic's `Zone` since ladder-on-base 2).
            None if s.init().is_none()
                && cx
                    .prelude
                    .role_ty(patina_host::roles::TypeRole::Marker)
                    .is_some() =>
            {
                if t.optional() {
                    diags.push(
                        Diagnostic::error(
                            "P0414",
                            t.range(),
                            "a setting that may be `none` holds a value written out in this compiler",
                        )
                        .help(format!(
                            "leave out the `?`: `{}` then always has a value",
                            name.text
                        )),
                    );
                }
                named = Some((tn.text.clone(), tn.range));
                cx.prelude.role_ty(patina_host::roles::TypeRole::Marker)
            }
            None => {
                diags.push(Diagnostic::error(
                    "P0201",
                    tn.range,
                    format!("there is no type `{}`", tn.text),
                ));
                None
            }
        }
    });
    // A list type refused is said once: its default is not read against it.
    if declared.is_none() && s.ty().is_some_and(|t| t.is_list()) {
        return None;
    }
    let with: Vec<(String, TextRange)> = s
        .ty()
        .map(|t| cx.prelude.with_of(cx.file, t))
        .unwrap_or_default();
    // A setting that points at a placed thing starts unset: the creator picks it in
    // the viewport (`let hill: Zone`) [M1].
    if let Some(ty) = declared
        && matches!(ty, Ty::Host(h) if h.repr == crate::ty::Repr::Placed)
    {
        if let Some(e) = s.init() {
            diags.push(Diagnostic::error(
                "P0413",
                e.range(),
                format!(
                    "`{}` points at a placed thing, which is picked in the viewport, not written",
                    name.text
                ),
            ));
        }
        return Some(SettingSig {
            name: name.text.clone(),
            name_range: name.range,
            ty,
            init: Const::Int(0),
            init_range: name.range,
            init_text: String::new(),
            plain_number: false,
            tooltip: tooltip(cx.src, s.syntax()),
            with,
            named,
            carries: false,
            range: None,
            public: s.is_pub(),
            // A team's lasting id is kept as a placed thing's is, but no editor
            // places a team.
            placed: cx.prelude.role_ty(patina_host::roles::TypeRole::Group) != Some(ty),
            was: s.was().iter().map(|t| t.text.clone()).collect(),
        });
    }
    let Some(e) = s.init() else {
        diags.push(
            Diagnostic::error(
                "P0410",
                name.range,
                format!("`{}` needs a default value", name.text),
            )
            .help("a setting's default is what each placed thing starts with: `let range = 4m`"),
        );
        return None;
    };
    // A range type that could not be read is said once: its default is not read
    // against it.
    if declared.is_none() && s.ty().is_some_and(|t| t.range_type().is_some()) {
        return None;
    }
    // A struct setting: its default written out, field by field [the owner's
    // decision, 2026-12-05].
    let as_struct = match declared {
        Some(d @ Ty::Struct(_)) => Some(d),
        Some(_) => None,
        None => struct_named(e, cx),
    };
    // A place setting: `Vec3(x: 0m, y: 2m, z: 0m)`, in the entity's frame [A2; the
    // owner's decision, 2026-12-05].
    let as_place = match declared {
        Some(d) if d.is_float_vector() => Some(d),
        Some(_) => None,
        None => place_named(e, cx),
    };
    let (init, ty, plain) = match (as_struct, as_place) {
        (Some(sty), _) => {
            let c = struct_setting(e, sty, &name.text, cx, diags)?;
            (c, sty, false)
        }
        (None, Some(pty)) => {
            let c = place_setting(e, &name.text, cx, diags)?;
            (c, pty, false)
        }
        (None, None) => setting_value(e, declared, cx, diags)?,
    };
    let (init, ty) = match declared {
        None => (init, ty),
        Some(d) => match fit(init.clone(), ty, d) {
            Some(fitted) => fitted,
            None => {
                diags.push(Diagnostic::error(
                    "P0301",
                    e.range(),
                    format!(
                        "`{}` is {}, but its default is {}",
                        name.text,
                        a_type(cx.prelude, d),
                        a_type(cx.prelude, ty)
                    ),
                ));
                (init, d)
            }
        },
    };
    if ty == Ty::None {
        diags.push(
            Diagnostic::error(
                "P0412",
                e.range(),
                format!(
                    "`{}` starts as `none`, so say what it holds otherwise",
                    name.text
                ),
            )
            .help(format!(
                "give it a type, `let {}: Type? = none`, with `Type` what it holds when it isn't `none`, such as `int`",
                name.text
            )),
        );
        return None;
    }
    let init_text = cx
        .src
        .get(e.range().start as usize..e.range().end as usize)
        .unwrap_or_default()
        .to_string();
    if let Some(r) = &range {
        default_in_range(r, &init, &init_text, e.range(), &name.text, diags);
    }
    Some(SettingSig {
        name: name.text.clone(),
        name_range: name.range,
        ty,
        init,
        init_range: e.range(),
        init_text,
        // The range says the unit: a plain range is plain numbers on purpose.
        plain_number: plain && range.is_none(),
        tooltip: tooltip(cx.src, s.syntax()),
        with,
        named: None,
        carries: false,
        range,
        public: s.is_pub(),
        placed: false,
        was: s.was().iter().map(|t| t.text.clone()).collect(),
    })
}

/// The kinds of number a range may be of: what the inspector's number control
/// takes [E6].
fn range_kind(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::Int | Ty::Float | Ty::Angle | Ty::Distance | Ty::Time
    )
}

/// A setting's range type, read: its ends and step as constants of one kind of
/// number, the low end first and the step above zero [E6]. `None` when it is
/// refused (reported).
fn range_type(
    r: ast::RangeType<'_>,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<(SettingRange, Ty)> {
    let text = cx
        .src
        .get(r.range().start as usize..r.range().end as usize)
        .unwrap_or_default()
        .to_string();
    // A missing end is the parser's error already.
    let (low_e, high_e) = (r.low()?, r.high()?);
    let end = |e: ast::Expr<'_>, diags: &mut Vec<Diagnostic>| -> Option<(Const, Ty)> {
        match written(e, None, cx.prelude, cx.file, diags) {
            Written::Value(c, ty, _) if range_kind(ty) => Some((c, ty)),
            Written::Reported => None,
            _ => {
                diags.push(
                    Diagnostic::error(
                        "P0934",
                        e.range(),
                        "a range's ends are numbers written out: plain, or a distance, an angle or a time",
                    )
                    .help("`1..8`, `0.0..0.2`, `1m..30m`, `0deg..360deg`"),
                );
                None
            }
        }
    };
    let low = end(low_e, diags);
    let high = end(high_e, diags);
    let ((low, low_ty), (high, high_ty)) = (low?, high?);
    let ty = if low_ty == high_ty {
        low_ty
    } else if matches!(
        (low_ty, high_ty),
        (Ty::Int, Ty::Float) | (Ty::Float, Ty::Int)
    ) {
        // `0..0.2`: one end whole, the other not. A whole-number range holds whole
        // numbers only, so say which this is.
        let (whole, at) = if low_ty == Ty::Int {
            (low_e, low_e.range())
        } else {
            (high_e, high_e.range())
        };
        let written = whole.0.text();
        diags.push(
            Diagnostic::error(
                "P0935",
                at,
                format!("`{text}` mixes a whole number and a decimal: a whole-number range holds whole numbers only"),
            )
            .help(format!("for decimals write both ends as decimals: `{written}.0`"))
            .fix(format!("Write {written}.0"), at, format!("{written}.0")),
        );
        return None;
    } else {
        diags.push(Diagnostic::error(
            "P0935",
            r.range(),
            format!(
                "`{text}` goes from {} to {}: write both ends as the same kind of number",
                a_type(cx.prelude, low_ty),
                a_type(cx.prelude, high_ty)
            ),
        ));
        return None;
    };
    let (lo, hi) = (const_number(&low)?, const_number(&high)?);
    if lo >= hi {
        let (lt, ht) = (low_e.0.text(), high_e.0.text());
        let mut d = Diagnostic::error(
            "P0936",
            r.range(),
            format!("a range runs from its low end up to its high end, and `{text}` doesn't"),
        );
        if lo > hi {
            d = d.fix(
                format!("Write {ht}..{lt}"),
                TextRange::new(low_e.range().start, high_e.range().end),
                format!("{ht}..{lt}"),
            );
        }
        diags.push(d);
        return None;
    }
    let step = match r.step() {
        None => None,
        Some(step_e) => {
            let (c, sty) = end(step_e, diags)?;
            let Some((c, _)) = fit(c, sty, ty) else {
                diags.push(Diagnostic::error(
                    "P0935",
                    step_e.range(),
                    format!(
                        "the range is {}, so its step is too, and this is {}",
                        a_type(cx.prelude, ty),
                        a_type(cx.prelude, sty)
                    ),
                ));
                return None;
            };
            if const_number(&c).is_none_or(|v| v <= 0.0) {
                diags.push(Diagnostic::error(
                    "P0937",
                    step_e.range(),
                    "a step is more than zero: the notches go up from the low end",
                ));
                return None;
            }
            Some(c)
        }
    };
    Some((
        SettingRange {
            low,
            high,
            step,
            at: r.range(),
            text,
        },
        ty,
    ))
}

/// The default sits inside its range and, with a step, on a notch [E6]: `let size:
/// 0..100 step 5 = 22` is an error, with the notches either side as fixes.
fn default_in_range(
    r: &SettingRange,
    init: &Const,
    init_text: &str,
    at: TextRange,
    name: &str,
    diags: &mut Vec<Diagnostic>,
) {
    let Some(v) = const_number(init) else { return };
    let (lo, hi, step) = r.bounds();
    let range = &r.text;
    if v < lo || v > hi {
        diags.push(
            Diagnostic::error(
                "P0938",
                at,
                format!("`{name}` starts at `{init_text}`, outside its range `{range}`"),
            )
            .help("a setting stays inside its range, from one end to the other: a host's editor offers no value outside it"),
        );
        return;
    }
    let Some(step) = step else { return };
    let k = (v - lo) / step;
    if (k - k.round()).abs() <= 1e-9 * k.abs().max(1.0) {
        return;
    }
    let below = lo + k.floor() * step;
    // The notch above, unless the range ends before it.
    let above = Some(lo + k.ceil() * step).filter(|a| *a <= hi + 1e-9 * hi.abs().max(1.0));
    let mut d = Diagnostic::error(
        "P0939",
        at,
        format!("`{init_text}` isn't a step of `{range}`"),
    );
    match written_as(init_text, v) {
        Some(show) => {
            let b = show(below);
            match above.map(&show) {
                Some(a) => {
                    d = d
                        .help(format!(
                            "values snap to the steps, and the default starts on one: the nearest are `{b}` and `{a}`"
                        ))
                        .fix(format!("Use {b}"), at, b.clone())
                        .fix(format!("Use {a}"), at, a);
                }
                None => {
                    d = d
                        .help(format!(
                            "values snap to the steps, and the default starts on one: the nearest is `{b}`"
                        ))
                        .fix(format!("Use {b}"), at, b.clone());
                }
            }
        }
        None => {
            d = d.help("values snap to the steps, and the default starts on one");
        }
    }
    diags.push(d);
}

/// How to write a canonical value in the unit `text` (a default as written) uses:
/// `22` gives `20`, `0.3` gives `0.25`, `20deg` gives `15deg`. `None` when the unit's
/// scale can't be told from `text` (a `0` with a unit).
fn written_as(text: &str, canonical: f64) -> Option<impl Fn(f64) -> String> {
    let t = text.trim();
    let digits = t
        .char_indices()
        .take_while(|(_, c)| c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
        .last()
        .map_or(0, |(i, c)| i + c.len_utf8());
    let (number, unit) = t.split_at(digits);
    let n: f64 = number.replace('_', "").parse().ok()?;
    let decimal = number.contains('.');
    let scale = if unit.is_empty() {
        1.0
    } else if n != 0.0 {
        canonical / n
    } else {
        return None;
    };
    let unit = unit.to_string();
    Some(move |v: f64| {
        let x = v / scale;
        let rounded = (x * 1e6).round() / 1e6;
        let mut s = if rounded.fract() == 0.0 && !decimal {
            format!("{}", rounded as i64)
        } else {
            let s = format!("{rounded:.6}");
            let s = s.trim_end_matches('0');
            if s.ends_with('.') {
                format!("{s}0")
            } else {
                s.to_string()
            }
        };
        s.push_str(&unit);
        s
    })
}

/// A setting's default: a value written out (see [`written`]), an asset or a model
/// part. Gives its value, type and whether it is a plain number other than `0`.
fn setting_value(
    e: ast::Expr<'_>,
    want: Option<Ty>,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<(Const, Ty, bool)> {
    match e.kind() {
        ExprKind::Literal(t) if t.kind == SyntaxKind::Asset => {
            asset(t, want, cx, diags).map(|(c, ty)| (c, ty, false))
        }
        // `entity.model.part("hinge")`: a part of the entity's model, by name.
        ExprKind::Call {
            callee: Some(c),
            args,
        } => {
            let ExprKind::Field {
                base: Some(model),
                name: Some(part),
            } = c.kind()
            else {
                return not_constant(e, diags);
            };
            let ExprKind::Field {
                base: Some(ent),
                name: Some(model_name),
            } = model.kind()
            else {
                return not_constant(e, diags);
            };
            let is_entity = matches!(ent.kind(), ExprKind::Name(t) if t.text == "entity");
            let is_part =
                |m: &crate::prelude::HostMember| cx.prelude.lowering_of(m).is_some_and(|l| l.part);
            let model_member = cx.prelude.member(cx.prelude.carrier(), &model_name.text);
            let part_member = model_member.and_then(|m| cx.prelude.member(m.result, &part.text));
            let arg = args.first().and_then(|a| a.value());
            match (is_entity, part_member, arg.map(|a| a.kind())) {
                // A part named by text with `{…}`: nothing fills them in (P0479).
                (true, Some(pm), Some(ExprKind::Text(lit))) if is_part(pm) && args.len() == 1 => {
                    fixed_text(&lit.token(), diags);
                    None
                }
                (true, Some(pm), Some(ExprKind::Literal(t)))
                    if t.kind == SyntaxKind::Str && is_part(pm) && args.len() == 1 =>
                {
                    if !fixed_text(t, diags) {
                        return None;
                    }
                    Some((Const::Part(ast::string_value(t)), pm.result, false))
                }
                _ => not_constant(e, diags),
            }
        }
        ExprKind::Paren(Some(inner)) => setting_value(inner, want, cx, diags),
        ExprKind::List(items) => list_value(e, items, want, cx, diags),
        // A group kind's unit where a value of the group kind's type is
        // wanted: its kind, keyed like the unit (`Party` is `game:party`)
        // [M6; rung 13].
        ExprKind::Name(t)
            if want.and_then(|w| group_kind(cx.prelude, w)).is_some()
                && cx.prelude.unit_keys.contains_key(&t.text) =>
        {
            let (ty, kind) = want.and_then(|w| group_kind(cx.prelude, w))?;
            let key = cx.prelude.unit_keys[&t.text].clone();
            if !cx.assets.has(&key, kind) {
                diags.push(no_group_kind(cx.prelude, kind, t, &key));
                return None;
            }
            Some((Const::Asset(key), ty, false))
        }
        _ => match written(e, want, cx.prelude, cx.file, diags) {
            Written::Value(c, ty, _) => {
                let zero = c == Const::Int(0) || c == Const::float(0.0);
                Some((c, ty, matches!(ty, Ty::Int | Ty::Float) && !zero))
            }
            Written::Reported => None,
            Written::BareCase(case, range) => {
                diags.push(bare_case(cx.prelude, &case, range));
                None
            }
            Written::Not => not_constant(e, diags),
        },
    }
}

/// The host type carried as a group kind's asset that `ty` is, or holds as an
/// optional, with that asset kind: what a group kind's unit names where it is
/// wanted (Manifold's `TeamKind`) [M6; rung 13].
pub(crate) fn group_kind(prelude: &HostPrelude, ty: Ty) -> Option<(Ty, &str)> {
    let inner = match ty {
        Ty::Opt(t) => *t,
        t => t,
    };
    let Ty::Host(h) = inner else { return None };
    let kind = prelude.types.get(h.id as usize)?.asset_kind.as_deref()?;
    let (kind, _) = prelude.surface.groups.get_key_value(kind)?;
    Some((inner, kind.as_str()))
}

/// The group kind whose entry the data declares at unit key `key`, if any.
pub(crate) fn group_of<'p>(
    prelude: &'p HostPrelude,
    assets: &Assets,
    key: &str,
) -> Option<&'p str> {
    prelude
        .surface
        .groups
        .keys()
        .find(|kind| assets.has(key, kind))
        .map(String::as_str)
}

/// The word and data directory of the profile's first group kind, for a message
/// about one that isn't declared.
fn first_group(prelude: &HostPrelude) -> (&str, &str) {
    prelude
        .surface
        .groups
        .values()
        .next()
        .map_or(("group", "groups"), |g| (g.word.as_str(), g.files.as_str()))
}

/// A unit named as a group's kind (of group kind `kind`) whose entry the mod's
/// data doesn't declare.
pub(crate) fn no_group_kind(
    prelude: &HostPrelude,
    kind: &str,
    name: &SyntaxToken,
    key: &str,
) -> Diagnostic {
    let (word, files) = prelude
        .surface
        .group(kind)
        .map_or(("group", "groups"), |g| (g.word.as_str(), g.files.as_str()));
    let file = key.split_once(':').map_or(key, |(_, n)| n);
    Diagnostic::error(
        "P0219",
        name.range,
        format!(
            "`{}` is a {word}'s kind only where the data declares the {word} kind `{key}`",
            name.text
        ),
    )
    .help(format!(
        "a {word}'s kind is its {}, keyed like it: declare `data/{files}/{file}.ron` with `id: \"{key}\"`",
        prelude.words().noun("holder")
    ))
}

/// The struct a setting's default names by building one (`Rule(count: 3)`), when
/// no type is written.
fn struct_named(e: ast::Expr<'_>, cx: &ItemCx<'_>) -> Option<Ty> {
    let ExprKind::Call {
        callee: Some(c), ..
    } = e.kind()
    else {
        return None;
    };
    let ExprKind::Name(t) = c.kind() else {
        return None;
    };
    cx.prelude.strukt(&t.text).map(|sig| sig.ty)
}

/// The place a setting's default names by writing one (`Vec3(x: 1m, y: 0m, z: 0m)`),
/// when no type is written: the prelude's `Vec3`.
fn place_named(e: ast::Expr<'_>, cx: &ItemCx<'_>) -> Option<Ty> {
    let ExprKind::Call {
        callee: Some(c), ..
    } = e.kind()
    else {
        return None;
    };
    let ExprKind::Name(t) = c.kind() else {
        return None;
    };
    cx.prelude
        .host_ty(&t.text)
        .filter(|ty| ty.is_float_vector())
}

/// The three axes of a place setting, in order.
const PLACE_AXES: [&str; 3] = ["x", "y", "z"];

/// A place setting's default, `Vec3(x: 1m, y: 2m, z: 0m)`: each axis labelled and a
/// distance written out, in the entity's frame (x east, y up, z south of the entity
/// as it was placed, turned with it). Every axis is given: a place has no default
/// of its own [A2; the owner's decision, 2026-12-05].
fn place_setting(
    e: ast::Expr<'_>,
    setting: &str,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<Const> {
    let (callee, args) = match e.kind() {
        ExprKind::Paren(Some(inner)) => return place_setting(inner, setting, cx, diags),
        ExprKind::Call {
            callee: Some(c),
            args,
        } => (c, args),
        _ => {
            diags.push(
                Diagnostic::error(
                    "P0409",
                    e.range(),
                    "a place setting's default is the place written out: `Vec3(x: 0m, y: 0m, z: 0m)`",
                )
                .help("each axis labelled, a distance from the entity in its own frame"),
            );
            return None;
        }
    };
    let named_vec3 = matches!(callee.kind(), ExprKind::Name(t)
        if cx.prelude.host_ty(&t.text).is_some_and(Ty::is_float_vector));
    if !named_vec3 {
        diags.push(Diagnostic::error(
            "P0301",
            e.range(),
            format!(
                "`{setting}` is a `Vec3`, and its default isn't one: write `Vec3(x: 0m, y: 0m, z: 0m)`"
            ),
        ));
        return None;
    }
    let mut given: [Option<Const>; 3] = [None, None, None];
    let mut ok = true;
    for a in args {
        let (Some(label), Some(v)) = (a.label(), a.value()) else {
            diags.push(
                Diagnostic::error(
                    "P0430",
                    a.range(),
                    "each value of a `Vec3` says which axis it is",
                )
                .help("write `x: 1m`, `y: 1m` or `z: 1m`"),
            );
            ok = false;
            continue;
        };
        let Some(i) = PLACE_AXES.iter().position(|x| *x == label.text) else {
            diags.push(
                Diagnostic::error(
                    "P0431",
                    label.range,
                    format!("`Vec3` has no field `{}`", label.text),
                )
                .help("its axes are `x`, `y` and `z`"),
            );
            ok = false;
            continue;
        };
        if given[i].is_some() {
            diags.push(Diagnostic::error(
                "P0432",
                label.range,
                format!("`{}` is given twice", label.text),
            ));
            ok = false;
            continue;
        }
        match field_setting_value(v, Ty::Distance, &label.text, cx, diags) {
            Some(c) => given[i] = Some(c),
            None => ok = false,
        }
    }
    if !ok {
        return None;
    }
    let mut out = Vec::with_capacity(3);
    for (axis, c) in PLACE_AXES.iter().zip(given) {
        match c {
            Some(c) => out.push(c),
            None => {
                diags.push(
                    Diagnostic::error(
                        "P0433",
                        e.range(),
                        format!("this `Vec3` needs its `{axis}`"),
                    )
                    .help("a place setting writes all three axes: `Vec3(x: 0m, y: 2m, z: 0m)`"),
                );
                return None;
            }
        }
    }
    Some(Const::Struct(out))
}

/// Whether a field of a struct setting holds a value written out: a number (with
/// its unit), a bool, an enum case, a string, one of those that may be `none`, or
/// a struct of those.
pub(crate) fn struct_setting_field(ty: Ty) -> bool {
    match ty {
        Ty::Int
        | Ty::Float
        | Ty::Bool
        | Ty::Enum(_)
        | Ty::Str
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate => true,
        Ty::Opt(t) => !matches!(*t, Ty::Opt(_) | Ty::Struct(_)) && struct_setting_field(*t),
        Ty::Struct(s) => s.fields.iter().all(|(_, t)| struct_setting_field(*t)),
        _ => false,
    }
}

/// A struct setting's default, `Rule(count: 3, delay: 2s)`: each field labelled
/// and written out, a field left out at the struct's default, the fields in the
/// struct's order. A field with no default must be given; a struct of anything
/// but values written out isn't a setting [the owner's decision, 2026-12-05].
fn struct_setting(
    e: ast::Expr<'_>,
    ty: Ty,
    setting: &str,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<Const> {
    let Some(sig) = cx.prelude.struct_of(ty) else {
        return not_constant(e, diags);
    };
    let shape = sig.shape();
    if let Some((f, fty)) = shape.fields.iter().find(|(_, t)| !struct_setting_field(*t)) {
        diags.push(
            Diagnostic::error(
                "P0418",
                e.range(),
                format!(
                    "a struct setting holds values written out: numbers, bools, enum cases, strings and structs of those, and `{}`'s `{f}` holds {}",
                    sig.name,
                    a_type(cx.prelude, *fty)
                ),
            )
            .help(format!("keep `{setting}` in a `var`, or give it a setting of its own for each value")),
        );
        return None;
    }
    let (callee, args) = match e.kind() {
        ExprKind::Paren(Some(inner)) => return struct_setting(inner, ty, setting, cx, diags),
        ExprKind::Call {
            callee: Some(c),
            args,
        } => (c, args),
        _ => {
            diags.push(
                Diagnostic::error(
                    "P0409",
                    e.range(),
                    format!(
                        "a struct setting's default is the struct written out: `{}(field: value, …)`",
                        sig.name
                    ),
                )
                .help("each field labelled and written out; one left out takes the struct's default"),
            );
            return None;
        }
    };
    match callee.kind() {
        ExprKind::Name(t) if cx.prelude.strukt(&t.text).is_some_and(|s| s.ty == ty) => {}
        _ => {
            diags.push(Diagnostic::error(
                "P0301",
                e.range(),
                format!(
                    "`{setting}` is {}, and its default isn't one: write `{}(field: value, …)`",
                    a_type(cx.prelude, ty),
                    sig.name
                ),
            ));
            return None;
        }
    }
    let mut given: Vec<Option<Const>> = vec![None; shape.fields.len()];
    let mut ok = true;
    for a in args {
        let (Some(label), Some(v)) = (a.label(), a.value()) else {
            diags.push(
                Diagnostic::error(
                    "P0430",
                    a.range(),
                    format!("each value of a `{}` says which field it is", sig.name),
                )
                .help(format!(
                    "write `field: value`; the fields are {}",
                    shape
                        .fields
                        .iter()
                        .map(|(f, _)| format!("`{f}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
            );
            ok = false;
            continue;
        };
        let Some((i, want)) = shape.field(&label.text) else {
            let mut d = Diagnostic::error(
                "P0431",
                label.range,
                format!("`{}` has no field `{}`", sig.name, label.text),
            );
            if let Some(c) = closest(&label.text, shape.fields.iter().map(|(f, _)| f.as_str())) {
                d = d.help(format!("did you mean `{c}`?"));
            }
            diags.push(d);
            ok = false;
            continue;
        };
        if given[i].is_some() {
            diags.push(Diagnostic::error(
                "P0432",
                label.range,
                format!("`{}` is given twice", label.text),
            ));
            ok = false;
            continue;
        }
        match field_setting_value(v, want, &label.text, cx, diags) {
            Some(c) => given[i] = Some(c),
            None => ok = false,
        }
    }
    if !ok {
        return None;
    }
    let mut out = Vec::with_capacity(given.len());
    for (i, slot) in given.into_iter().enumerate() {
        match slot.or_else(|| sig.defaults.get(i).cloned().flatten()) {
            Some(c) => out.push(c),
            // Its default is a mistake, reported where it is written.
            None if sig.broken.get(i) == Some(&true) => return None,
            None => {
                diags.push(
                    Diagnostic::error(
                        "P0433",
                        e.range(),
                        format!("this `{}` needs its `{}`", sig.name, shape.fields[i].0),
                    )
                    .help("a field with no default is written in the setting's default"),
                );
                return None;
            }
        }
    }
    Some(Const::Struct(out))
}

/// One field's value in a struct setting's default: written out, as the field's
/// type; a struct field is itself written out.
fn field_setting_value(
    v: ast::Expr<'_>,
    want: Ty,
    field: &str,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<Const> {
    if let Ty::Struct(_) = want {
        return struct_setting(v, want, field, cx, diags);
    }
    match written(v, Some(want), cx.prelude, cx.file, diags) {
        Written::Value(c, vty, range) => match fit(c, vty, want) {
            Some((c, _)) => Some(c),
            None => {
                diags.push(Diagnostic::error(
                    "P0301",
                    range,
                    format!(
                        "`{field}` is {}, and this is {}",
                        a_type(cx.prelude, want),
                        a_type(cx.prelude, vty)
                    ),
                ));
                None
            }
        },
        Written::Reported => None,
        Written::BareCase(case, range) => {
            diags.push(bare_case(cx.prelude, &case, range));
            None
        }
        Written::Not => {
            diags.push(
                Diagnostic::error(
                    "P0409",
                    v.range(),
                    "a struct setting's fields are values written out in this compiler",
                )
                .help("write the value itself: a number with its unit, a bool, an enum case or a string"),
            );
            None
        }
    }
}

fn not_constant<T>(e: ast::Expr<'_>, diags: &mut Vec<Diagnostic>) -> Option<T> {
    diags.push(
        Diagnostic::error(
            "P0409",
            e.range(),
            "a setting's default must be a value written out in this compiler",
        )
        .help("write the value itself: a number with its unit, an asset, an enum case or `entity.model.part(\"name\")`"),
    );
    None
}

/// An asset literal: its key, and its type from the kind the catalog gives the key.
/// A key that is several kinds scripts can name (an item and a sound) is the one
/// `want` says, and must be told which when nothing says.
/// A tag's key as the engine knows it, its only identity: `@ns:tag/a/b` in source
/// is `ns:a.b`. Patina's spelling is compile-time syntax, resolved here: run-time
/// values, data files and saves carry this key (owner, 2026-11-22; item 657).
pub fn tag_engine_key(key: &str) -> String {
    let key = key.trim_start_matches('@');
    match key.split_once(':') {
        Some((ns, rest)) => {
            let rest = rest.strip_prefix("tag/").unwrap_or(rest);
            format!("{ns}:{}", rest.replace('/', "."))
        }
        None => key.replace('/', "."),
    }
}

/// [`tag_engine_key`] the other way, for what a person reads: `ns:a.b` as source
/// spells it, `ns:tag/a/b` (the catalog's key of the tag).
pub fn tag_source_key(key: &str) -> String {
    match key.split_once(':') {
        Some((ns, rest)) if !rest.starts_with("tag/") => {
            format!("{ns}:tag/{}", rest.replace('.', "/"))
        }
        _ => key.to_string(),
    }
}

/// An asset's value: its key, a tag's as the engine knows it ([`tag_engine_key`]).
fn asset_value(kind: &str, key: String) -> Const {
    Const::Asset(if kind == "tag" {
        tag_engine_key(&key)
    } else {
        key
    })
}

pub fn asset(
    t: &SyntaxToken,
    want: Option<Ty>,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<(Const, Ty)> {
    let mut key = t.text.trim_start_matches('@').to_string();
    // A key the entry was released under: the entry, warned as a deprecated name
    // is, until its mod's next major version [X6, renamed data keys].
    if let Some(now) = cx.assets.renamed(&key) {
        diags.push(
            Diagnostic::warning("P0449", t.range, format!("`@{key}` was renamed `@{now}`"))
                .help("the old key works until its mod's next major version")
                .fix(format!("Use @{now}"), t.range, format!("@{now}")),
        );
        key = now.to_string();
    }
    // The kind a message names a key by: one scripts can name, if it is any.
    let kind_of = |key: &str| -> Option<&str> {
        cx.assets
            .kinds_of(key)
            .find(|k| cx.prelude.asset_type(k).is_some())
            .or_else(|| cx.assets.kinds_of(key).next())
    };
    let Some(first) = kind_of(&key) else {
        let close = closest(&key, cx.assets.keys());
        let kind = close.and_then(kind_of).unwrap_or("asset");
        let mut d = Diagnostic::error(
            "P0601",
            t.range,
            format!("There is no {kind} named `{key}`."),
        );
        if let Some(c) = close {
            d = d.help(format!("Did you mean `@{c}`?")).fix(
                format!("Use @{c}"),
                t.range,
                format!("@{c}"),
            );
        }
        diags.push(d);
        return None;
    };
    // A kind several types name (`Prefab`, `Archetype`) is the one wanted, if one
    // is: `victim == @game:golem` compares like with like.
    let wanted = want.map(|w| w.inner().unwrap_or(w));
    let typed: Vec<(&str, Ty)> = cx
        .assets
        .kinds_of(&key)
        .filter_map(|k| {
            let named = wanted.filter(|w| cx.prelude.kind_of_asset_type(*w) == Some(k));
            named.or_else(|| cx.prelude.asset_type(k)).map(|ty| (k, ty))
        })
        .collect();
    // A mod names its own assets and its dependencies' (decisions X1): one that
    // only a mod it does not depend on declares is an error where it is named.
    let mut theirs = |kind: &str| {
        if let Some(owner) = cx.assets.stranger(&key, kind) {
            diags.push(
                Diagnostic::error(
                    "P0606",
                    t.range,
                    format!(
                        "`@{key}` is declared by the mod `{owner}`, which this mod does not depend on"
                    ),
                )
                .help(format!(
                    "add `{owner} = \"*\"` under `[deps]` in mod.toml (or the versions of `{owner}` it works with)"
                )),
            );
        }
    };
    match typed.as_slice() {
        [] => {
            diags.push(Diagnostic::error(
                "P0602",
                t.range,
                format!("`{key}` is a {first}, which scripts can't use on this host yet"),
            ));
            None
        }
        [(kind, ty)] => {
            theirs(kind);
            Some((asset_value(kind, key), *ty))
        }
        several => {
            if let Some((kind, ty)) = several.iter().find(|(_, ty)| Some(*ty) == wanted) {
                theirs(kind);
                return Some((asset_value(kind, key), *ty));
            }
            let kinds: Vec<String> = several
                .iter()
                .map(|(k, _)| {
                    let an = k.starts_with(['a', 'e', 'i', 'o', 'u']);
                    format!("{} {k}", if an { "an" } else { "a" })
                })
                .collect();
            let example = type_name(cx.prelude, several[0].1);
            diags.push(
                Diagnostic::error(
                    "P0604",
                    t.range,
                    format!("`{key}` is {}: say which is meant", kinds.join(" and ")),
                )
                .help(format!(
                    "give what it is kept in a type, such as `let found: {example} = @{key}`"
                )),
            );
            None
        }
    }
}

/// A quantity token's value in its canonical unit, and its type: `90deg` is
/// `(π/2, angle)`.
pub fn quantity(text: &str) -> Option<(f64, Ty)> {
    // `2/s`: so many a second [T5].
    if let Some(num) = text.strip_suffix("/s")
        && num
            .chars()
            .all(|c| c.is_ascii_digit() || c == '_' || c == '.')
    {
        return Some((num.replace('_', "").parse().ok()?, Ty::Rate));
    }
    // `30/min`: so many a minute, kept a second (dec:185-190).
    if let Some((num, per)) = text.split_once('/')
        && num
            .chars()
            .all(|c| c.is_ascii_digit() || c == '_' || c == '.')
    {
        let n: f64 = num.replace('_', "").parse().ok()?;
        return Some((n / seconds_of(per)?, Ty::Rate));
    }
    let split = text
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    let (num, unit) = text.split_at(split);
    let n: f64 = num.replace('_', "").parse().ok()?;
    // A distance over a time over a time: an acceleration, kept in metres a second
    // squared (`9.8m/s/s`) [P4, revised 2026-12-01].
    if let Some((d, rest)) = unit.split_once('/')
        && let Some((per, per2)) = rest.split_once('/')
    {
        let metres = match d {
            "m" => 1.0,
            "cm" => 0.01,
            _ => return None,
        };
        return Some((
            n * metres / (seconds_of(per)? * seconds_of(per2)?),
            Ty::Acceleration,
        ));
    }
    // An angle over a time: a spin, kept in radians a second (`180deg/s`,
    // `0.5turn/s`) [D10].
    if let Some((a, per)) = unit.split_once('/')
        && let Some(angle) = radians(n, a)
    {
        return Some((angle / seconds_of(per)?, Ty::Spin));
    }
    // A distance over a time: a speed, kept in metres a second (`5m/min`).
    if let Some((d, per)) = unit.split_once('/')
        && !matches!(unit, "m/s" | "cm/s" | "km/h")
    {
        let metres = match d {
            "m" => 1.0,
            "cm" => 0.01,
            _ => return None,
        };
        return Some((n * metres / seconds_of(per)?, Ty::Speed));
    }
    if let Some(angle) = radians(n, unit) {
        return Some((angle, Ty::Angle));
    }
    Some(match unit {
        "ms" => (n / 1000.0, Ty::Time),
        "s" => (n, Ty::Time),
        "min" => (n * 60.0, Ty::Time),
        "h" => (n * 3600.0, Ty::Time),
        "d" => (n * 86400.0, Ty::Time),
        "m" => (n, Ty::Distance),
        "cm" => (n / 100.0, Ty::Distance),
        "km" => (n * 1000.0, Ty::Distance),
        "m/s" => (n, Ty::Speed),
        "cm/s" => (n / 100.0, Ty::Speed),
        "km/h" => (n / 3.6, Ty::Speed),
        _ => return None,
    })
}

/// `n` of an angle unit (`deg`, `rad`, `turn`) in radians.
fn radians(n: f64, unit: &str) -> Option<f64> {
    Some(match unit {
        "deg" => n * std::f64::consts::PI / 180.0,
        "rad" => n,
        "turn" => n * std::f64::consts::TAU,
        _ => return None,
    })
}

/// Seconds in one of a time unit a rate or a speed is over; none for a tick, whose
/// length is the world's.
fn seconds_of(unit: &str) -> Option<f64> {
    Some(match unit {
        "ms" => 0.001,
        "s" => 1.0,
        "min" => 60.0,
        "h" => 3600.0,
        "d" => 86400.0,
        _ => return None,
    })
}

/// Whether a quantity is counted in the host's ticks (`20t`, `2/t`, a unit its
/// profile declares `ticks`): how long a tick lasts is the host's, so no constant
/// holds one.
fn in_ticks(text: &str, prelude: &HostPrelude) -> bool {
    let unit = text.trim_start_matches(|c: char| c.is_ascii_digit() || c == '_' || c == '.');
    let per = unit.rsplit_once('/').map_or(unit, |(_, per)| per);
    let types = &prelude.surface.types;
    types.is_ticks(unit) || (per != unit && types.is_ticks(per))
}

/// The count of a whole quantity of the host's ticks (`20` of `20t`), if `text` is
/// one: a number glued to a unit the host's profile declares `ticks`.
pub(crate) fn ticks_count<'t>(text: &'t str, prelude: &HostPrelude) -> Option<&'t str> {
    let split = text.find(|c: char| !(c.is_ascii_digit() || c == '_' || c == '.'))?;
    let (n, unit) = text.split_at(split);
    (!n.is_empty() && prelude.surface.types.is_ticks(unit)).then_some(n)
}

/// A literal token's value and type.
/// Whether text written where a value is fixed (a starting value, a default, a
/// part's name) has no `{…}`: nothing fills one in there, and it would be kept as
/// written. Each one is an error (P0479), with the fix that writes the braces as
/// text.
pub(crate) fn fixed_text(t: &SyntaxToken, diags: &mut Vec<Diagnostic>) -> bool {
    if t.kind != SyntaxKind::Str {
        return true;
    }
    let mut fixed = true;
    for part in ast::string_parts(t) {
        let ast::StrPart::Interp { range, src } = part else {
            continue;
        };
        fixed = false;
        // The braces with what is between them.
        let at = TextRange::new(range.start.saturating_sub(1), range.end + 1);
        diags.push(
            Diagnostic::error(
                "P0479",
                at,
                format!("a value written here is fixed text: `{{{src}}}` isn't filled in"),
            )
            .help("work the text out in code (a handler, or `upgrade`), or write the braces as text: `\\{`")
            .fix("Write the braces as text", TextRange::empty(at.start), "\\"),
        );
    }
    fixed
}

pub fn literal(
    t: &SyntaxToken,
    prelude: &HostPrelude,
    diags: &mut Vec<Diagnostic>,
) -> Option<(Const, Ty)> {
    match t.kind {
        SyntaxKind::Int => {
            let digits: String = t.text.chars().filter(|c| *c != '_').collect();
            match digits.parse::<i64>() {
                Ok(n) => Some((Const::Int(n), Ty::Int)),
                Err(_) => {
                    diags.push(Diagnostic::error(
                        "P0302",
                        t.range,
                        format!("`{}` is too big for an int", t.text),
                    ));
                    None
                }
            }
        }
        SyntaxKind::Float => {
            let digits: String = t.text.chars().filter(|c| *c != '_').collect();
            digits
                .parse::<f64>()
                .ok()
                .map(|x| (Const::float(x), Ty::Float))
        }
        SyntaxKind::Quantity => match quantity(&t.text) {
            Some((x, ty)) => Some((Const::float(x), ty)),
            None if in_ticks(&t.text, prelude) => {
                diags.push(
                    Diagnostic::error(
                        "P0902",
                        t.range,
                        format!(
                            "`{}` is counted in ticks, whose length is the {}: only a timer's interval (`on every 20t`) takes it, and a time anywhere else is in `ms`, `s`, `min`, `h` or `d`",
                            t.text,
                            prelude.words().noun("host's")
                        ),
                    )
                    .help("write it in seconds or minutes (`2/s`, `30/min`, `0.5s`)"),
                );
                None
            }
            None => {
                diags.push(Diagnostic::error(
                    "P0902",
                    t.range,
                    format!("`{}` ends in a unit the language doesn't have", t.text),
                ));
                None
            }
        },
        SyntaxKind::Str => Some((Const::Str(ast::string_value(t)), Ty::Str)),
        // `20:00`: a time of day, in seconds from midnight [A8].
        SyntaxKind::Clock => {
            let (h, m) = t.text.split_once(':')?;
            let (h, m): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
            if h > 23 || m > 59 {
                diags.push(
                    Diagnostic::error(
                        "P0302",
                        t.range,
                        format!(
                            "`{}` is no time of day: the day runs from `00:00` to `23:59`",
                            t.text
                        ),
                    )
                    .help("write the hour from 00 to 23 and the minute from 00 to 59"),
                );
                return None;
            }
            // The host's clock type: a host with none has no clock literal.
            let Some(clock) = prelude.clock() else {
                diags.push(Diagnostic::error(
                    "P0302",
                    t.range,
                    format!("`{}`: this host has no time of day", t.text),
                ));
                return None;
            };
            Some((Const::Int(h * 3600 + m * 60), clock))
        }
        SyntaxKind::Ident if t.text == "true" => Some((Const::Bool(true), Ty::Bool)),
        SyntaxKind::Ident if t.text == "false" => Some((Const::Bool(false), Ty::Bool)),
        _ => None,
    }
}

/// The type a parameter names, from the prelude.
fn param_type(
    t: Option<ast::TypeRef<'_>>,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<Ty> {
    written_type_in(cx.prelude, cx.file, cx.conserved, t?, diags)
}

/// What a type written in a mod's own code is: a built-in, one of the prelude's,
/// the mod's or a dependency's (by its bare name, or its mod's first [X1]), an
/// amount of the mod, a list of one of those, each maybe missing (`T?`). A trait's
/// name is a thing that offers it [X3]. `Ty::Error` for one that names nothing
/// (reported here); `None` for one the parser could not read.
pub fn written_type(
    prelude: &HostPrelude,
    conserved: &[String],
    t: ast::TypeRef<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<Ty> {
    written_type_in(prelude, "", conserved, t, diags)
}

/// P0933: a range written as the type of something other than a setting (a var, a
/// parameter, a struct's field, a case's value), whose values are numbers [E6].
pub(crate) fn range_is_no_type(r: ast::RangeType<'_>) -> Diagnostic {
    Diagnostic::error(
        "P0933",
        r.range(),
        "a range is a setting's type: it bounds the values a host's editor offers",
    )
    .help("here, write the type its values have: `int`, `float`, `distance` or `angle`")
}

/// [`written_type`], in file `file`, whose `import`s rename types [X1].
pub fn written_type_in(
    prelude: &HostPrelude,
    file: &str,
    conserved: &[String],
    t: ast::TypeRef<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<Ty> {
    let written_type = |prelude: &HostPrelude,
                        conserved: &[String],
                        t: ast::TypeRef<'_>,
                        diags: &mut Vec<Diagnostic>| {
        written_type_in(prelude, file, conserved, t, diags)
    };
    let optional = |ty: Ty| if t.optional() { Ty::opt(ty) } else { ty };
    // `[int: Listing]` [A5]. Its keys are ints, strings or players [rung 13].
    if t.is_map() {
        let key_ref = t.item()?;
        let key = written_type(prelude, conserved, key_ref, diags)?;
        let value = written_type(prelude, conserved, t.map_value()?, diags)?;
        if key.is_error() || value.is_error() {
            return Some(Ty::Error);
        }
        if !map_key_ok(key) {
            diags.push(Diagnostic::error(
                "P0920",
                key_ref.range(),
                format!(
                    "a map's keys are {}, and this is {}",
                    map_keys_said(prelude),
                    a_type(prelude, key)
                ),
            ));
            return Some(Ty::Error);
        }
        // A one-of-a-kind value is kept in a cell named by its int key
        // (`listings/7`) [A5, A6; decided 2026-12-08]: a number names the cell the
        // same in every save and on every host, as text or a handle need not.
        if key != Ty::Int && value.is_unique() {
            diags.push(
                Diagnostic::error(
                    "P0920",
                    key_ref.range(),
                    format!(
                        "a map that holds {} has int keys: each entry is kept under its number",
                        prelude.words().noun("held")
                    ),
                )
                .help("key it by an int, and keep the name in the value"),
            );
            return Some(Ty::Error);
        }
        return Some(optional(Ty::map(key, value)));
    }
    if t.is_list() {
        let item = written_type(prelude, conserved, t.item()?, diags)?;
        return Some(optional(Ty::list(item)));
    }
    if !mod_known(prelude, t, diags) {
        return Some(Ty::Error);
    }
    // `0..100 step 5` is what a setting may hold: a slider's ends [E6]. Anywhere
    // else a value of it is a number.
    if let Some(r) = t.range_type() {
        diags.push(range_is_no_type(r));
        return Some(Ty::Error);
    }
    let tn = t.name()?;
    // As the mod holds it: by its mod when qualified, as the file names it bare
    // otherwise [X1].
    let named = prelude.type_written(file, t).unwrap_or(&tn.text);
    let found = if prelude.engine_qualified(t) {
        // `engine.Aim` [the owner's decision, 2026-12-04].
        prelude.host_ty(named)
    } else {
        prelude.ty(named).or_else(|| {
            conserved
                .iter()
                .position(|a| *a == named)
                .map(|i| Ty::Conserved(i as u16))
        })
    };
    Some(match found {
        // A trait some struct offers, or a `pub data` kind's records hold, is a value
        // of any struct offering it: a function taking one is the mod's own generic
        // function [X3; lang-core-4; R9-1]. Any other trait is a thing found in the
        // world (PROVISIONAL).
        Some(Ty::Trait(i)) if prelude.is_value_trait(i) => optional(Ty::Trait(i)),
        Some(Ty::Trait(i)) => optional(Ty::Thing(i)),
        Some(ty) => optional(ty),
        None => {
            diags.push(no_type(prelude, tn));
            Ty::Error
        }
    })
}

/// A file's `import`s, checked ([`imports_of`]).
#[derive(Default)]
pub struct Imports {
    pub imports: Vec<crate::prelude::Import>,
    pub diagnostics: Vec<Diagnostic>,
}

/// The `import`s of file `file`: each names a mod this one depends on and a `pub`
/// unit or type of it (`import beltworks.Conveyor`), which the file then calls
/// by that name or by the one after `as` (`as Belt`) [D6, X1]. `surfaces` is what
/// each dependency declares `pub`, and `own` the names the mod's own code declares:
/// an import never takes one of them, as the mod's own names win.
pub fn imports_of(
    prelude: &HostPrelude,
    file: &str,
    tree: &SyntaxNode,
    surfaces: &BTreeMap<String, std::collections::BTreeSet<String>>,
    own: &std::collections::BTreeSet<String>,
) -> Imports {
    let mut out = Imports::default();
    let Some(sf) = ast::SourceFile::cast(tree) else {
        return out;
    };
    for i in sf.imports() {
        let (Some(m), Some(n), Some(called)) = (i.module(), i.name(), i.called()) else {
            continue;
        };
        // The mod's id, its `-`s written `_` (`import base_logic.Zone`) [the
        // owner's decision, 2026-12-04].
        let id = match prelude.mod_named(m) {
            Ok(id) => id.to_string(),
            Err(d) => {
                out.diagnostics.push(*d);
                continue;
            }
        };
        if id == prelude.module {
            out.diagnostics.push(
                Diagnostic::error(
                    "P0608",
                    m.range,
                    format!("`{}` is this mod: its own names need no `import`", m.text),
                )
                .fix("Remove the import", i.range(), ""),
            );
            continue;
        }
        let names = surfaces.get(&id);
        if !names.is_some_and(|ns| ns.contains(&n.text)) {
            let mut d = Diagnostic::error(
                "P0201",
                n.range,
                format!("`{id}` has nothing `pub` named `{}`", n.text),
            );
            if let Some(c) = names.and_then(|ns| closest(&n.text, ns.iter().map(String::as_str))) {
                d = d.help(format!("did you mean `{c}`?"));
            }
            out.diagnostics.push(d);
            continue;
        }
        if !is_capitalized(&called.text) {
            type_name_check("Imported", called, &mut out.diagnostics);
            continue;
        }
        if own.contains(&called.text) {
            out.diagnostics.push(
                Diagnostic::error(
                    "P0404",
                    called.range,
                    format!(
                        "`{}` is this mod's own name: import `{}.{}` under another with `as`",
                        called.text, m.text, n.text
                    ),
                )
                .help("the mod's own names win, so an import never takes one"),
            );
            continue;
        }
        if out.imports.iter().any(|x| x.called == called.text) {
            out.diagnostics.push(Diagnostic::error(
                "P0404",
                called.range,
                format!("`{}` is imported twice in this file", called.text),
            ));
            continue;
        }
        let unit = prelude
            .dep_units
            .iter()
            .any(|(dm, dn, _)| *dm == id && *dn == n.text);
        let held = prelude.type_of_mod(&id, &n.text);
        // The types are declared after: one of a dependency's is in scope unless the
        // host's own has the name.
        let ty = prelude.ty(held).is_none();
        if !unit && !ty {
            // A type of its that the mod's own, the engine's or another dependency's
            // name keeps out of scope, or a block or an amount.
            let d = if called.text == n.text {
                None
            } else {
                Some(Diagnostic::error(
                    "P0609",
                    called.range,
                    format!(
                        "renaming `{id}`'s `{}` isn't built in this compiler yet: only a dependency's components and the types in scope are renamed",
                        n.text
                    ),
                ))
            };
            out.diagnostics.extend(d);
            continue;
        }
        out.imports.push(crate::prelude::Import {
            file: file.to_string(),
            called: called.text.clone(),
            module: id,
            name: n.text.clone(),
        });
    }
    out
}

/// P0609: a unit's name two dependencies share, written bare: which is
/// meant? Qualifying it says, and so does an `import` [X1].
pub fn clash_error(name: &str, kind: &str, a: &str, b: &str, at: TextRange) -> Diagnostic {
    Diagnostic::error(
        "P0609",
        at,
        format!(
            "`{name}` is {} of both `{a}` and `{b}`, so this can't say which.",
            crate::surface::a(kind)
        ),
    )
    .help(format!(
        "Say which: `{0}.{name}`, or name one for this file with `import {0}.{name} as …` at its top.",
        // As code writes the mod's id: a `-` of it as `_` [the owner's decision,
        // 2026-12-04].
        a.replace('-', "_")
    ))
}

/// "There is no type" for a name that names none; when two dependencies both
/// declare it, that is why [X1].
pub fn no_type(prelude: &HostPrelude, name: &SyntaxToken) -> Diagnostic {
    match prelude.clash(&name.text) {
        Some((a, b)) => Diagnostic::error(
            "P0609",
            name.range,
            format!(
                "`{}` is a type of both `{a}` and `{b}`, so this can't say which.",
                name.text
            ),
        )
        .help(format!(
            "Say which: `{1}.{0}`, or name one for this file with `import {1}.{0} as …` at its top.",
            name.text,
            a.replace('-', "_")
        )),
        None => Diagnostic::error(
            "P0201",
            name.range,
            format!("there is no type `{}`", name.text),
        ),
    }
}

/// The mod a written type names first (`beltworks.Conveyor`) is one this mod
/// depends on, and has the type [X1]. A mod it does not depend on is unknown here:
/// one error at the mod's name, and the type is read no further.
pub fn mod_known(prelude: &HostPrelude, t: ast::TypeRef<'_>, diags: &mut Vec<Diagnostic>) -> bool {
    let Some(q) = t.qualifier() else { return true };
    // `engine.Loot`: the engine's type the mod's own of the name hides [the owner's
    // decision, 2026-12-04].
    if prelude.engine_qualified(t) {
        if let Some(n) = t.name()
            && prelude.host_ty(&n.text).is_none()
        {
            diags.push(Diagnostic::error(
                "P0201",
                n.range,
                format!(
                    "the {} has no type `{}`",
                    prelude.words().noun("host"),
                    n.text
                ),
            ));
            return false;
        }
        return true;
    }
    // `base_logic.Zone`: the mod's id, its `-`s written `_` [the owner's decision,
    // 2026-12-04].
    let id = match prelude.mod_named(q) {
        Ok(id) => id,
        Err(d) => {
            diags.push(*d);
            return false;
        }
    };
    if let Some(n) = t.name()
        && let held = prelude.type_of_mod(id, &n.text)
        && prelude.ty(held).is_some()
        && prelude.mod_of(held) != id
    {
        diags.push(Diagnostic::error(
            "P0201",
            n.range,
            format!("`{}` has no type `{}`", q.text, n.text),
        ));
        return false;
    }
    true
}

/// "frostcraft doesn't depend on beltworks.", at the mod's name [X1].
pub fn no_dependency(prelude: &HostPrelude, q: &SyntaxToken) -> Diagnostic {
    let me = if prelude.module.is_empty() {
        "This mod"
    } else {
        prelude.module.as_str()
    };
    Diagnostic::error(
        "P0608",
        q.range,
        format!("{me} doesn't depend on {}.", q.text),
    )
    .help(format!(
        "A mod you don't depend on is unknown here. Use a trait from a mod both depend on, or add `{}` under `[deps]` in mod.toml.",
        q.text
    ))
}

/// The first `wait` of a body's own code: the word itself.
fn first_wait(body: &SyntaxNode) -> Option<TextRange> {
    if body.kind == SyntaxKind::StartExpr {
        return None;
    }
    if body.kind == SyntaxKind::WaitExpr {
        return Some(body.tokens().next().map_or(body.range, |t| t.range));
    }
    body.nodes().find_map(first_wait)
}

/// Every name a body refers to (for suggesting a parameter's new name).
fn names_in(node: &SyntaxNode, out: &mut Vec<String>) {
    for c in &node.children {
        if let patina_syntax::SyntaxElement::Node(n) = c {
            if n.kind == SyntaxKind::NameRef
                && let Some(t) = n.token_kind(SyntaxKind::Ident)
            {
                out.push(t.text.clone());
            }
            names_in(n, out);
        }
    }
}

/// A parameter that reuses a member's name [C7]: the error, with a better name. A name
/// the body uses that starts with the parameter's is the one meant (`open` for
/// `opening`); otherwise `new_<name>`.
fn param_clash(
    sig: &UnitSig,
    named: &[(String, TextRange)],
    pname: &SyntaxToken,
    body: Option<&SyntaxNode>,
    diags: &mut Vec<Diagnostic>,
) {
    let taken = |name: &str| named.iter().find(|(n, _)| n == name).map(|(_, r)| *r);
    let Some(member) = taken(&pname.text) else {
        return;
    };
    let mut used = Vec::new();
    if let Some(b) = body {
        names_in(b, &mut used);
    }
    let better = used
        .into_iter()
        .find(|n| n.starts_with(&pname.text) && *n != pname.text && taken(n).is_none())
        .unwrap_or_else(|| format!("new_{}", pname.text));
    diags.push(
        Diagnostic::error(
            "P0202",
            pname.range,
            format!("`{}` already belongs to `{}`.", pname.text, sig.name),
        )
        .label(member, "the member")
        .help(format!(
            "A parameter can't reuse a member's name, so it's always clear which one you mean. Rename it, for example to `{better}`."
        ))
        .fix(format!("Rename to {better}"), pname.range, better.clone()),
    );
}

fn fn_sig(
    sig: &UnitSig,
    named: &[(String, TextRange)],
    f: ast::FnMember<'_>,
    member_index: usize,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<FnSig> {
    let name = f.name()?;
    lower_name_check(name, diags);
    mod_name_check(cx.prelude, name, diags);
    // The function's code: its block, or a one-line function's `=>` value [T2].
    let code: Option<&SyntaxNode> = f
        .body()
        .map(|b| b.syntax())
        .or_else(|| f.arrow_value().map(|v| v.0));
    let mut params = Vec::new();
    let mut rest = false;
    let count = f.params().count();
    for (i, p) in f.params().enumerate() {
        let Some(label) = p.name() else { continue };
        // `for length: time`: callers write `for:`, the body reads `length` [C12].
        let pname = p.inner().unwrap_or(label);
        if p.inner().is_none()
            && (patina_syntax::is_reserved(&label.text)
                || matches!(label.text.as_str(), "true" | "false"))
        {
            diags.push(
                Diagnostic::error(
                    "P0225",
                    label.range,
                    format!(
                        "the body can't read `{}`: give it a name, `{} length: time`",
                        label.text, label.text
                    ),
                )
                .help(format!(
                    "callers still write `{}:`; the name after it is what the function's code reads",
                    label.text
                )),
            );
        }
        lower_name_check(pname, diags);
        mod_name_check(cx.prelude, pname, diags);
        param_clash(sig, named, pname, code, diags);
        // A parameter of a mod's function takes what it is given [A6]: `look` is the
        // host prelude's word in this compiler (Q7).
        if let Some(l) = p.look() {
            diags.push(
                Diagnostic::error(
                    "P0918",
                    l.range,
                    "`look` is written only in the host's prelude in this compiler",
                )
                .help("a parameter of a mod's function takes what it is given: hand it on, put it somewhere, or give it back"),
            );
        }
        // `d: Door`: one of the mod's units, which the whole mod's
        // [`unit_params`] finds; kept as an entity until then [the owner's
        // decision, 2026-12-05].
        let held = p.ty().and_then(|t| held_unit(cx, t));
        let written = match &held {
            Some(_) => p.ty().map(|t| {
                if t.optional() {
                    Ty::opt(cx.prelude.carrier())
                } else {
                    cx.prelude.carrier()
                }
            }),
            None => param_type(p.ty(), cx, diags),
        };
        let mut ty = match written {
            Some(t) => t,
            None => {
                diags.push(
                    Diagnostic::error(
                        "P0411",
                        pname.range,
                        format!("`{}` needs a type", pname.text),
                    )
                    .help(format!(
                        "write the type of value it takes after a colon, such as `{}: int`",
                        pname.text
                    )),
                );
                Ty::Error
            }
        };
        // `values: ..int`: any number of ints, given bare, a list inside [C12].
        if let Some(dots) = p.rest() {
            if i + 1 != count {
                diags.push(
                    Diagnostic::error(
                        "P0319",
                        dots.range,
                        "only the last parameter takes any number of values",
                    )
                    .help("move it last: the values after the others are its"),
                );
            } else if ty.item().is_some() {
                diags.push(Diagnostic::error(
                    "P0319",
                    dots.range,
                    "a parameter that takes any number of values takes them one by one, and a list isn't one",
                ));
            } else {
                rest = true;
                ty = Ty::list(ty);
            }
        }
        params.push(HandlerParam {
            name: pname.text.clone(),
            name_range: pname.range,
            label: p.inner().map(|_| label.text.clone()),
            ty,
            filter: None,
            // What it must carry, or for a list, what each of its items does:
            // `foes: [Entity with Enemy]`.
            with: p
                .ty()
                .map(|t| {
                    cx.prelude
                        .with_of(cx.file, t.item().unwrap_or(t))
                        .into_iter()
                        .map(|(w, _)| w)
                        .collect()
                })
                .unwrap_or_default(),
            with_at: p.ty().map_or(pname.range.end, |t| t.range().end),
            with_ranges: p
                .ty()
                .map(|t| {
                    cx.prelude
                        .with_of(cx.file, t.item().unwrap_or(t))
                        .into_iter()
                        .map(|(_, r)| r)
                        .collect()
                })
                .unwrap_or_default(),
            // What a call that leaves the parameter out passes: a value written out
            // (`in_group: string = ""`), filled in at the call, in this mod and in a
            // dependent alike (its surface writes the default) [base-lib-3; was
            // P0911].
            default: p
                .default()
                .and_then(|d| param_default(d, ty, cx.prelude, cx.file, diags)),
            held,
        });
    }
    let ret = f
        .ret()
        .map_or(Some(Ty::Unit), |t| cx.type_ref(t, diags))
        .unwrap_or(Ty::Error);
    let (waits_itself, calls) = code.map(crate::waits::body_calls).unwrap_or_default();
    let fails = f.fails().and_then(|t| param_type(Some(t), cx, diags));
    // An enum of reasons, whose cases may carry values (`too_poor(need: int)`) [A1, A3].
    if let Some(e) = fails
        && !matches!(e, Ty::Enum(_) | Ty::Payload(_) | Ty::Error)
    {
        diags.push(Diagnostic::error(
            "P0702",
            f.fails().map_or(name.range, |t| t.range()),
            "a function fails with an enum of reasons",
        ));
    }
    // A failed call is undone, so what it took is its caller's again: a reason that
    // carried it back would make two of it [A2, A6].
    if let Some(e) = fails
        && e.is_unique()
    {
        diags.push(
            Diagnostic::error(
                "P0702",
                f.fails().map_or(name.range, |t| t.range()),
                format!(
                    "a function can't fail with {}, which holds something one of a kind",
                    a_type(cx.prelude, e)
                ),
            )
            .help("a call that fails is undone, so its caller still has what it gave: leave it out of the reason"),
        );
    }
    // The amount its body mints: `Coins.mint(`.
    let mints = code.and_then(|b| {
        let toks: Vec<&SyntaxToken> = b
            .descendant_tokens()
            .into_iter()
            .filter(|t| !t.kind.is_trivia() && t.kind != SyntaxKind::Newline)
            .collect();
        toks.windows(3).find_map(|w| {
            (cx.conserved.contains(&w[0].text) && w[1].text == "." && w[2].text == "mint")
                .then(|| w[0].text.clone())
        })
    });
    Some(FnSig {
        marks: Vec::new(),
        name: name.text.clone(),
        name_range: name.range,
        public: f.is_pub(),
        internal: f.is_internal(),
        params,
        ret,
        fails,
        mints,
        qualified: format!("{}.{}", sig.name, name.text),
        member_index,
        waits: waits_itself,
        waits_itself,
        calls,
        of_handler: None,
        ret_range: f.ret().map_or(name.range, |t| t.range()),
        wait_at: code.and_then(first_wait),
        acts: f.acts(),
        default_of: None,
        timer: None,
        getter: None,
        held: None,
        rest,
    })
}

/// Whether `name` is something of the host's that an entity has and a unit may
/// need: a host type carried as its entity (`PathFollower`), which entities reach
/// by its name (`foe.PathFollower`).
pub fn host_part(prelude: &HostPrelude, name: &str) -> bool {
    matches!(prelude.host_ty(name), Some(Ty::Host(h)) if h.repr == crate::ty::Repr::Entity)
        && prelude.member(prelude.carrier(), name).is_some()
}

/// The receiver of `unit`'s kind through which its code reaches `name`, when `name`
/// is a part of the handle it runs for: a host type carried as an entity that the
/// type of one of the kind's global receivers has a member of by its name
/// (Manifold's `block.Inventory`, the container a block's cell hosts) [B3].
pub fn handle_part<'p>(prelude: &'p HostPrelude, unit: &UnitSig, name: &str) -> Option<&'p str> {
    if !matches!(prelude.host_ty(name), Some(Ty::Host(h)) if h.repr == crate::ty::Repr::Entity) {
        return None;
    }
    let kind = prelude.surface.kind(unit.kind()?.word(&prelude.surface)?)?;
    kind.receivers
        .iter()
        .filter(|(_, r)| **r == patina_host::surface::Receiver::Global)
        .map(|(g, _)| g.as_str())
        .find(|g| {
            prelude
                .global(g)
                .is_some_and(|g| prelude.member(g.result, name).is_some())
        })
}

/// Code as its words, spaces collapsed and comments left out: `1 / fire_rate`.
pub fn site_words(node: &SyntaxNode) -> String {
    node.descendant_tokens()
        .iter()
        .filter(|t| !t.kind.is_trivia() && t.kind != SyntaxKind::Newline)
        .map(|t| t.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The form of handler `h` of `sig`, if it is one: the core's `on every` and
/// `on start`, or one of the host's profile ([`HandlerForm`]). A form is written as
/// one word, and a word the unit's own events or the host's events name is no form.
fn form_of(sig: &UnitSig, h: ast::Handler<'_>, cx: &ItemCx<'_>) -> Option<HandlerForm> {
    let event = h.event();
    let [word] = event.as_slice() else {
        return None;
    };
    let word = word.text.as_str();
    if h.interval().is_some() {
        return (word == "every").then_some(HandlerForm::Every);
    }
    if cx.prelude.event(word).is_some() || sig.events.iter().any(|e| e.name == word) {
        return None;
    }
    if word == "start" {
        return Some(HandlerForm::Start);
    }
    let form = cx.words().0.handler_form(word)?;
    Some(HandlerForm::Host(word.to_string(), form.class))
}

fn handler_sig(
    sig: &mut UnitSig,
    members: &[(String, TextRange)],
    item: ast::KindItem<'_>,
    h: ast::Handler<'_>,
    member_index: usize,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<HandlerSig> {
    let prelude = cx.prelude;
    let host = cx.words();
    let event = h.event();
    let heard: Vec<&str> = event.iter().map(|t| t.text.as_str()).collect();
    let head = HandlerHead {
        handler: h,
        event: heard.join("."),
        call_name: host.call_name(h),
        form: form_of(sig, h, cx),
    };
    // The host's rules for a handler of its kind, before the core reads it.
    let step = ItemStep::Handler(&head);
    if !ask_host(cx, item, sig, &mut Vec::new(), diags, step) {
        return None;
    }
    let unit = sig.name.clone();
    let kind = sig.kind().and_then(|k| host.kind_decl(k));
    let kind_word = sig.kind().and_then(|k| k.word(host.0)).unwrap_or_default();
    let hears = kind.map(|k| &k.hears);
    // A kind that hears one event hears only that, and no other kind hears it.
    if let Some(only) = hears.and_then(|x| x.only.as_deref())
        && (head.call_name.is_some() || head.event != only)
    {
        diags.push(Diagnostic::error(
            patina_syntax::NOT_PATINA,
            h.event_range(),
            format!("a `{kind_word}` hears only `on {only}`"),
        ));
        return None;
    }
    if head.call_name.is_none()
        && hears.is_none_or(|x| x.only.is_none())
        && let Some((owner, _)) = host
            .0
            .kinds
            .iter()
            .find(|(_, k)| k.hears.only.as_deref() == Some(head.event.as_str()))
    {
        diags.push(Diagnostic::error(
            patina_syntax::NOT_PATINA,
            h.event_range(),
            format!("`{}` is heard by a `{owner}` alone", head.event),
        ));
        return None;
    }
    if let Some(name) = head.call_name {
        return call_sig(sig, members, h, name, member_index, cx, diags);
    }
    let words = h.event();
    let event_name: Vec<&str> = words.iter().map(|t| t.text.as_str()).collect();
    let event_name = event_name.join(".");
    let range = h.event_range();
    // An event of something of the host's the unit needs (`on mover.arrived`,
    // with `needs mover: PathFollower`) is the host's event of that name.
    let (words, event_name) = match words.as_slice() {
        [need, ev] => match sig
            .needs
            .iter()
            .find(|n| n.name == need.text && host_part(prelude, &n.unit))
        {
            Some(n) => (vec![*ev], format!("{}.{}", n.unit, ev.text)),
            None => (words, event_name),
        },
        _ => (words, event_name),
    };
    // The host's event for a tuned setting (Manifold's `on settings_changed`)
    // [dec:71-76] is heard for the unit's own settings: one with none hears nothing.
    if let [_] = words.as_slice()
        && let Some(changed) = prelude
            .surface
            .event_for(patina_host::roles::EventRole::SettingsChanged)
        && event_name == changed
        && sig.settings.is_empty()
        && prelude.event(changed).is_some()
    {
        diags.push(
            Diagnostic::error(
                "P0501",
                range,
                format!("`{unit}` has no settings, so `{changed}` never comes"),
            )
            .help(format!(
                "{} hears it when one of its own `let` settings is tuned, reset, given a new default or cleared",
                crate::surface::a(sig.noun(prelude))
            )),
        );
        return None;
    }
    // A host's form (Manifold's `on tick` [T5; dec:803, 831-832]): a timer whose
    // interval is one tick, so an entity's code runs on every tick its entity is in
    // the world.
    if let Some(HandlerForm::Host(form, HandlerFormClass::EveryTick)) = &head.form {
        if let Some(p) = prelude
            .words()
            .marked(h.modifiers(), ModifierClass::Rollback)
        {
            diags.push(crate::diag::common::rollback_on_wrong_event(
                prelude.words(),
                p.range,
                &event_name,
            ));
        }
        if hears.is_none_or(|x| !x.forms.contains(form)) {
            diags.push(Diagnostic::error(
                patina_syntax::NOT_PATINA,
                range,
                format!("a `{kind_word}` has no `on {form}`"),
            ));
            return None;
        }
        if let Some(p) = h.params().next() {
            diags.push(
                crate::diag::common::given_nothing(p.range(), &format!("on {form}"))
                    .help(format!("write `on {form} {{ … }}`")),
            );
        }
        return Some(HandlerSig {
            event: event_name,
            event_id: BindingId(0),
            script: None,
            event_range: range,
            params: Vec::new(),
            qualified: format!("{unit}.{form}"),
            member_index,
            rollback: None,
            action: None,
            source: None,
            every: Some(form.clone()),
            interval: None,
            ext: Default::default(),
            call_name: None,
        });
    }
    // `on start` [D5]: once, when the unit first exists on its entity (a
    // spawn, an add, a reload that adds it), on the engine's starting row of a
    // timer of its own. A copy a save restores has started already, and doesn't.
    if head.form == Some(HandlerForm::Start) {
        if let Some(p) = prelude
            .words()
            .marked(h.modifiers(), ModifierClass::Rollback)
        {
            diags.push(crate::diag::common::rollback_on_wrong_event(
                prelude.words(),
                p.range,
                &event_name,
            ));
        }
        if let Some(p) = h.params().next() {
            diags.push(
                crate::diag::common::given_nothing(p.range(), "on start").help(format!(
                    "write `on start {{ … }}`: the {}'s own vars and `entity` are there",
                    sig.noun(prelude)
                )),
            );
        }
        return Some(HandlerSig {
            event: event_name,
            event_id: BindingId(0),
            script: None,
            event_range: range,
            params: Vec::new(),
            qualified: format!("{unit}.start"),
            member_index,
            rollback: None,
            action: None,
            source: None,
            every: Some("start".to_string()),
            interval: None,
            ext: Default::default(),
            call_name: None,
        });
    }
    // A timer: `on every 0.5s` [T5]. How often is checked with its code.
    if head.form == Some(HandlerForm::Every)
        && let Some(how_often) = h.interval()
    {
        if let Some(p) = prelude
            .words()
            .marked(h.modifiers(), ModifierClass::Rollback)
        {
            diags.push(crate::diag::common::rollback_on_wrong_event(
                prelude.words(),
                p.range,
                &event_name,
            ));
        }
        // Named by how often as written, its form included: `every ~8min` and
        // `every 8min` are two timers [B4].
        let mut text = site_words(how_often.0);
        if h.every_random().is_some() {
            text = format!("~{text}");
        }
        if let Some(o) = prelude.words().option(h, TriggerOptionClass::Chance)
            && let (Some(w), Some(c)) = (o.word(), o.value())
        {
            text = format!("{text}, {}: {}", w.text, site_words(c.0));
        }
        let mut timer = HandlerSig {
            event: event_name,
            event_id: BindingId(0),
            script: None,
            event_range: range,
            params: Vec::new(),
            qualified: format!("{unit}.every {text}"),
            member_index,
            rollback: None,
            action: None,
            source: None,
            every: Some(text),
            interval: crate::interval::Interval::of(how_often, &sig.settings, prelude),
            ext: Default::default(),
            call_name: None,
        };
        // The host's rules for a timer of its kind (Manifold's block timers [B4]).
        let step = ItemStep::Timer {
            handler: h,
            sig: &mut timer,
        };
        ask_host(cx, item, sig, &mut Vec::new(), diags, step);
        return Some(timer);
    }
    // A script event: of a unit this one needs (`on hinge.opened`), or its own
    // (`on changed`) [T7].
    // A placed thing a setting points at that carries one of the mod's units
    // raises that unit's events: `on start_button.pressed` [T7].
    let source = match words.as_slice() {
        [of, _] => sig
            .settings
            .iter()
            .position(|s| s.named.is_some() && s.name == of.text),
        _ => None,
    };
    let script = match words.as_slice() {
        [_, ev] if source.is_some() => source.map(|i| {
            (
                sig.settings[i]
                    .named
                    .as_ref()
                    .map_or(String::new(), |n| n.0.clone()),
                ev.text.clone(),
            )
        }),
        [need, ev] if !prelude.surface.scopes.contains(&need.text) => sig
            .needs
            .iter()
            .find(|n| n.name == need.text)
            .map(|n| (n.unit.clone(), ev.text.clone())),
        // `on realm.happened`: an event one of the mod's attached units raises on the
        // carrier of a scope the profile names, which [`scope_events`] finds once every
        // unit is known
        // [O8, Q3; rung 13].
        [r, ev] if prelude.surface.scopes.contains(&r.text) => {
            Some((r.text.clone(), ev.text.clone()))
        }
        [ev] if prelude.event(&ev.text).is_none() && prelude.event(&event_name).is_none() => sig
            .events
            .iter()
            .any(|e| e.name == ev.text)
            .then(|| (sig.name.clone(), ev.text.clone())),
        _ => None,
    };
    // `on Watched.changed(thing)`: the event of a trait the mod names (its own,
    // `pub` or not, or a dependency's), heard from whatever offers it: in the mod,
    // and in any mod when other mods can name the trait. The handler is given the
    // thing that raised it [X3; crossmod-1 E1].
    let script = script.or_else(|| match words.as_slice() {
        [tr, ev] => prelude
            .traits
            .iter()
            .find(|t| t.name == tr.text)
            .filter(|t| t.events.iter().any(|e| e.name == ev.text))
            .map(|t| (trait_owner(&t.name), ev.text.clone())),
        _ => None,
    });
    if let Some(script) = script {
        // The names it gives the event's values, each with the type it wrote, if it
        // wrote one: the event says what they are ([`event_values`]). A `Player`
        // written for a value of one of the mod's own events or of a trait's event
        // filters, as it does an engine event's (`on health.died(by: Player)`):
        // [`event_values`] keeps it where the event's value is an `Entity`, in
        // server code [T7; P0503].
        let mut params = Vec::new();
        for p in h.params() {
            let Some(pn) = p.name() else { continue };
            lower_name_check(pn, diags);
            mod_name_check(cx.prelude, pn, diags);
            param_clash(sig, members, pn, h.body().map(|b| b.syntax()), diags);
            let written = p.ty().and_then(|t| cx.type_ref(t, diags));
            params.push(HandlerParam {
                name: pn.text.clone(),
                name_range: pn.range,
                label: None,
                ty: written.unwrap_or(Ty::None),
                filter: written.filter(|t| t.is_narrowed()),
                with: p
                    .ty()
                    .map(|t| {
                        cx.prelude
                            .with_of(cx.file, t)
                            .into_iter()
                            .map(|(w, _)| w)
                            .collect()
                    })
                    .unwrap_or_default(),
                with_at: p.ty().map_or(pn.range.end, |t| t.range().end),
                with_ranges: p
                    .ty()
                    .map(|t| {
                        cx.prelude
                            .with_of(cx.file, t)
                            .into_iter()
                            .map(|(_, r)| r)
                            .collect()
                    })
                    .unwrap_or_default(),
                default: None,
                held: None,
            });
        }
        if let Some(p) = prelude
            .words()
            .marked(h.modifiers(), ModifierClass::Rollback)
        {
            diags.push(crate::diag::common::rollback_on_wrong_event(
                prelude.words(),
                p.range,
                &event_name,
            ));
        }
        return Some(HandlerSig {
            event: event_name.clone(),
            event_id: BindingId(0),
            script: Some(script),
            event_range: range,
            params,
            qualified: format!("{unit}.{event_name}"),
            member_index,
            rollback: None,
            action: None,
            source,
            every: None,
            interval: None,
            ext: Default::default(),
            call_name: None,
        });
    }
    // A kind hears the host's events under its prefix by their short names (a
    // block's `on use` is `Block.use` [B1, B5]), and the ones it also hears by their
    // full names; a kind without the prefix never hears them.
    let found = match hears.and_then(|x| x.prefix.as_deref()) {
        Some(_) if hears.is_some_and(|x| x.also.contains(&event_name)) => {
            prelude.event(&event_name)
        }
        Some(prefix) => prelude.event(&format!("{prefix}{event_name}")),
        None if host.0.claimed_by_a_prefix(&event_name) => None,
        None => prelude.event(&event_name),
    };
    let Some(event) = found else {
        let prefix = hears.and_then(|x| x.prefix.as_deref());
        let known: Vec<&str> = prelude
            .events
            .iter()
            .filter_map(|e| match prefix {
                Some(p) => e.name.strip_prefix(p),
                None => (!host.0.claimed_by_a_prefix(&e.name)).then_some(e.name.as_str()),
            })
            .collect();
        let mut d = crate::diag::common::no_event(range, &event_name);
        if let Some(close) = closest(&event_name, known.iter().copied()) {
            d = d.help(format!("did you mean `{close}`?")).fix(
                format!("change it to `{close}`"),
                range,
                close,
            );
        } else {
            d = d.help(format!("events a {kind_word} hears: {}", known.join(", ")));
        }
        diags.push(d);
        return None;
    };
    let mut params = Vec::new();
    // The values written among the parameters (`on press(@game:cast)`): an input
    // action the handler hears [P1].
    let mut action: Option<String> = None;
    let mut action_slots = 0usize;
    let written: Vec<&SyntaxNode> = h
        .syntax()
        .node(SyntaxKind::ParamList)
        .map(|l| {
            l.nodes()
                .filter(|n| matches!(n.kind, SyntaxKind::Param | SyntaxKind::Arg))
                .collect()
        })
        .unwrap_or_default();
    let action_ty = prelude.asset_type("action");
    for (i, node) in written.iter().enumerate() {
        let Some(arg) = ast::Arg::cast(node) else {
            continue;
        };
        action_slots += 1;
        let wants_action = event.params.get(i).map(|p| p.ty) == action_ty && action_ty.is_some();
        let tok = arg.value().and_then(|v| match v.kind() {
            ExprKind::Literal(t) if t.kind == SyntaxKind::Asset => Some(t),
            _ => None,
        });
        match (wants_action, tok) {
            (true, Some(t)) => {
                if let Some((Const::Asset(key), ty)) = asset(t, action_ty, cx, diags) {
                    if Some(ty) == action_ty {
                        action = Some(key);
                    } else {
                        diags.push(Diagnostic::error(
                            "P0507",
                            t.range,
                            format!(
                                "`{}` isn't an input action, so `{event_name}` can't hear it",
                                t.text
                            ),
                        ));
                    }
                }
            }
            // `press` and `release` hear the action written first, as its key
            // (`on press(@game:cast)`) [P1]; every other value is named.
            (true, None) => {
                let mut d = Diagnostic::error(
                    "P0508",
                    arg.range(),
                    format!(
                        "`{event_name}` hears the input action written here as its key, `@game:cast`, not a value"
                    ),
                );
                if let Some(key) = arg.value().and_then(|v| match v.kind() {
                    ExprKind::Literal(t) if t.kind == SyntaxKind::Str => {
                        let key = ast::string_value(t);
                        key.contains(':').then(|| format!("@{key}"))
                    }
                    _ => None,
                }) {
                    d = d.fix(format!("Use {key}"), arg.range(), key);
                }
                diags.push(d);
            }
            _ => diags.push(Diagnostic::error(
                "P0508",
                arg.range(),
                format!("`{event_name}` takes a name for each value it gives here, not a value"),
            )),
        }
    }
    if event.params.first().map(|p| p.ty) == action_ty
        && action_ty.is_some()
        && action.is_none()
        && action_slots == 0
    {
        diags.push(Diagnostic::error(
            "P0509",
            range,
            format!(
                "`{event_name}` needs the input action it hears: `on {event_name}(@game:cast)`"
            ),
        ));
    }
    let mut named = 0usize;
    for (i, node) in written.iter().enumerate() {
        let Some(p) = ast::Param::cast(node) else {
            continue;
        };
        named += 1;
        let _ = named;
        let Some(pname) = p.name() else { continue };
        let Some(ep) = event.params.get(i) else {
            diags.push(crate::diag::common::nothing_for(
                p.range(),
                &event_name,
                event.params.len(),
                &pname.text,
            ));
            continue;
        };
        lower_name_check(pname, diags);
        mod_name_check(cx.prelude, pname, diags);
        param_clash(sig, members, pname, h.body().map(|b| b.syntax()), diags);
        let base = ep.ty;
        let with: Vec<String> = p
            .ty()
            .map(|t| {
                cx.prelude
                    .with_of(cx.file, t)
                    .into_iter()
                    .map(|(w, _)| w)
                    .collect()
            })
            .unwrap_or_default();
        let with_at = p.ty().map_or(pname.range.end, |t| t.range().end);
        let with_ranges: Vec<TextRange> = p
            .ty()
            .map(|t| {
                cx.prelude
                    .with_of(cx.file, t)
                    .into_iter()
                    .map(|(_, r)| r)
                    .collect()
            })
            .unwrap_or_default();
        // The type as written, its `?` with it: a value the event may not have is
        // written `T?` (`on killed(kind: Archetype?)`).
        let (ty, filter) = match p.ty().and_then(|t| t.name().map(|n| (t, n))) {
            None => (base, None),
            Some((t, tn)) => match prelude
                .ty(&tn.text)
                .map(|x| if t.optional() { Ty::opt(x) } else { x })
            {
                Some(t) if t == base => (base, None),
                Some(t) if t.is_narrowed() && base.is_carrier() => (t, Some(t)),
                Some(t) => {
                    diags.push(crate::diag::common::value_is_not(
                        tn.range,
                        &event_name,
                        &ep.name,
                        &a_type(prelude, base),
                        &a_type(prelude, t),
                    ));
                    (Ty::Error, None)
                }
                None => {
                    diags.push(Diagnostic::error(
                        "P0201",
                        tn.range,
                        format!("there is no type `{}`", tn.text),
                    ));
                    (Ty::Error, None)
                }
            },
        };
        params.push(HandlerParam {
            name: pname.text.clone(),
            name_range: pname.range,
            label: None,
            ty,
            filter,
            with,
            with_at,
            with_ranges,
            default: None,
            held: None,
        });
    }
    let rollback = prelude
        .words()
        .marked(h.modifiers(), ModifierClass::Rollback)
        .map(|t| t.range);
    // A rollback modifier stands only on the events its profile lists.
    if let Some(p) = rollback
        && !rollback_hears(host, &event_name)
    {
        diags.push(crate::diag::common::rollback_on_wrong_event(
            host,
            p,
            &event_name,
        ));
    }
    let qualified = match &action {
        Some(a) => format!("{unit}.{event_name}@{a}"),
        None => format!("{unit}.{event_name}"),
    };
    let mut heard = HandlerSig {
        event: event_name.clone(),
        event_id: event.id,
        script: None,
        event_range: range,
        params,
        qualified,
        member_index,
        rollback,
        action,
        source: None,
        every: None,
        interval: None,
        call_name: None,
        ext: Default::default(),
    };
    // The host's rules for a handler of one of its events (Manifold's client code
    // hears the frame [P6]).
    let step = ItemStep::Heard {
        handler: h,
        sig: &mut heard,
    };
    ask_host(cx, item, sig, &mut Vec::new(), diags, step);
    Some(heard)
}

/// Whether a rollback modifier (`predicted`) may stand on a handler of `event`: the
/// events its profile lists, or any when it lists none.
fn rollback_hears(words: Words<'_>, event: &str) -> bool {
    words
        .0
        .modifiers
        .values()
        .filter(|m| m.class == ModifierClass::Rollback)
        .all(|m| m.events.is_empty() || m.events.iter().any(|e| e == event))
}

/// A value a request carries as it is: a number, a bool, a string or an enum case
/// [A7].
fn call_plain(ty: Ty) -> bool {
    matches!(ty, Ty::Int | Ty::Float | Ty::Bool | Ty::Str | Ty::Enum(_))
}

/// A place or a thing a request may carry [D1]: a `Vec3` (three finite numbers), a
/// `BlockPos` (three whole numbers) or an `Entity` (sent as the id its sender's
/// client knows it by, and found again on arrival in that client's view). Neither
/// optional nor with a default in this compiler.
pub fn call_place(ty: Ty) -> bool {
    match ty {
        t if t.is_carrier() => true,
        Ty::Host(h) => h.repr.layout().is_some_and(|l| l.vector),
        _ => false,
    }
}

/// Where a record a request carries is found [rung 13, spec 1.11]: a kind's root,
/// whose id is its entry's key, or a record directly in one (a field, or a list
/// field, of the root), whose full id is `<entry key>/<id>`. The kind, and the
/// root's field (none for the root itself). One place only: a record found in two
/// would say neither.
pub fn call_record(prelude: &HostPrelude, ty: Ty) -> Option<(usize, Option<usize>)> {
    let sig = prelude.structs.iter().find(|s| s.ty == ty)?;
    if !sig
        .shape()
        .fields
        .iter()
        .any(|(n, t)| n == "id" && *t == Ty::Str)
    {
        return None;
    }
    let mut found = Vec::new();
    for (k, kind) in prelude.data_kinds.iter().enumerate() {
        let root = &prelude.structs[kind.root as usize];
        if root.ty == ty {
            found.push((k, None));
        }
        for (f, (_, t)) in root.shape().fields.iter().enumerate() {
            if *t == ty || *t == Ty::list(ty) {
                found.push((k, Some(f)));
            }
        }
    }
    match found.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// A request value's default, written out: of its type, or `none` for one that
/// may be none. A record has none: it is found by what is sent.
fn call_default(
    d: ast::Expr<'_>,
    ty: Ty,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<Const> {
    if let Ty::Struct(_) = ty {
        diags.push(Diagnostic::error(
            "P0512",
            d.range(),
            "a record a request carries takes no default: it is found by the id sent",
        ));
        return None;
    }
    let inner = match ty {
        Ty::Opt(t) => *t,
        t => t,
    };
    match written(d, Some(ty), cx.prelude, cx.file, diags) {
        Written::Value(c, t, _) if t == ty || t == inner || (t == Ty::None && ty != inner) => {
            Some(c)
        }
        Written::Reported => None,
        _ => {
            diags.push(Diagnostic::error(
                "P0512",
                d.range(),
                format!(
                    "a request's default is {} written out",
                    a_type(cx.prelude, ty)
                ),
            ));
            None
        }
    }
}

/// A function parameter's default [base-lib-3]: a value of its type written out, known
/// before any code runs, as a var's start and a setting's default are (P0409). It is
/// filled in at the call, in the mod and in a dependent. A request's default is
/// [`call_default`]'s (P0512).
pub(crate) fn param_default(
    d: ast::Expr<'_>,
    ty: Ty,
    prelude: &HostPrelude,
    file: &str,
    diags: &mut Vec<Diagnostic>,
) -> Option<Const> {
    let inner = match ty {
        Ty::Opt(t) => *t,
        t => t,
    };
    if let Ty::Struct(_) = inner {
        diags.push(
            Diagnostic::error(
                "P0409",
                d.range(),
                "a struct parameter takes no default in this compiler",
            )
            .help("leave the default out, and pass the struct at each call"),
        );
        return None;
    }
    match written(d, Some(ty), prelude, file, diags) {
        // A whole number written out is that float, as anywhere one is wanted [B8].
        Written::Value(Const::Int(n), Ty::Int, _) if inner == Ty::Float => {
            Some(Const::float(n as f64))
        }
        Written::Value(c, t, _) if t == ty || t == inner || (t == Ty::None && ty != inner) => {
            Some(c)
        }
        Written::Reported => None,
        _ => {
            diags.push(
                Diagnostic::error(
                    "P0409",
                    d.range(),
                    format!(
                        "a parameter's default is {} written out",
                        a_type(prelude, ty)
                    ),
                )
                .help("write the value itself, such as `0`, `true`, `\"\"` or `0s`"),
            );
            None
        }
    }
}

/// `on request sell(player: Player, slot: int, price: int)` [A7]: who sent it
/// first, then the values it carries, each of a kind a request can carry. What a
/// request carries is not checked by the engine: the handler's code decodes it, and
/// drops a request whose values are not these.
fn call_sig(
    sig: &UnitSig,
    members: &[(String, TextRange)],
    h: ast::Handler<'_>,
    name: &SyntaxToken,
    member_index: usize,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<HandlerSig> {
    let unit = &sig.name;
    let range = h.event_range();
    let family = h
        .family()
        .and_then(|f| f.word())
        .map_or("", |w| w.text.as_str());
    let event = format!("{family} {}", name.text);
    if let Some(p) = cx.words().marked(h.modifiers(), ModifierClass::Rollback) {
        diags.push(crate::diag::common::rollback_on_wrong_event(
            cx.words(),
            p.range,
            &event,
        ));
    }
    if sig.local_side.is_some() {
        diags.push(crate::diag::common::local_hears(cx.words(), range, &event));
    }
    let mut params = Vec::new();
    for (i, p) in h.params().enumerate() {
        let Some(pn) = p.name() else { continue };
        lower_name_check(pn, diags);
        mod_name_check(cx.prelude, pn, diags);
        param_clash(sig, members, pn, h.body().map(|b| b.syntax()), diags);
        let written = p.ty().and_then(|t| cx.type_ref(t, diags));
        let at = p.ty().map_or(pn.range, |t| t.range());
        let ty = match (i, written) {
            (_, Some(t)) if t.is_error() => t,
            // Who sent it.
            (0, None) => cx.prelude.narrowed(),
            (0, Some(t)) if t.is_narrowed() => t,
            (0, Some(_)) => {
                diags.push(call_sender(cx.prelude, &name.text, at));
                Ty::Error
            }
            (_, Some(t)) if call_plain(t) || call_place(t) => t,
            // One that may be left out or sent as none [rung 13].
            (_, Some(t @ Ty::Opt(inner))) if call_plain(*inner) => t,
            // A data record, sent as its full id and found in its kind's entries
            // [rung 13, spec 1.11].
            (_, Some(t @ Ty::Struct(_))) if call_record(cx.prelude, t).is_some() => t,
            (_, Some(_)) => {
                diags.push(
                    Diagnostic::error(
                        "P0512",
                        at,
                        "a request's values are numbers, bools, strings, enum cases, optionals of those, places, entities and data records in this compiler",
                    )
                    .help("`int`, `float`, `bool`, `string`, an enum whose cases carry nothing, one of those with `?`, a `Vec3`, a `BlockPos`, an `Entity`, or a record of a kind of data, sent by its id"),
                );
                Ty::Error
            }
            (_, None) => {
                diags.push(Diagnostic::error(
                    "P0512",
                    pn.range,
                    format!("a request's value says what it is: `{}: int`", pn.text),
                ));
                Ty::Error
            }
        };
        // A default: what a value left out is. Every value after one with a
        // default has one too: values are sent in order [rung 13].
        let default = match (p.default(), i) {
            (Some(d), 0) => {
                diags.push(Diagnostic::error(
                    "P0512",
                    d.range(),
                    "the sender is always there: it takes no default",
                ));
                None
            }
            (Some(_), _) if ty.is_error() => None,
            (Some(d), _) if call_place(ty) => {
                diags.push(Diagnostic::error(
                    "P0512",
                    d.range(),
                    "a place or an entity a request carries takes no default: it is always sent",
                ));
                None
            }
            (Some(d), _) => call_default(d, ty, cx, diags),
            (None, _) => None,
        };
        if default.is_none()
            && p.default().is_none()
            && i > 0
            && params
                .iter()
                .skip(1)
                .any(|q: &HandlerParam| q.default.is_some())
        {
            diags.push(
                Diagnostic::error(
                    "P0512",
                    pn.range,
                    format!(
                        "`{}` comes after a value with a default, so it needs one too: values are sent in order",
                        pn.text
                    ),
                )
                .help("put the values with defaults last"),
            );
        }
        params.push(HandlerParam {
            name: pn.text.clone(),
            name_range: pn.range,
            label: None,
            ty,
            filter: None,
            with: p
                .ty()
                .map(|t| {
                    cx.prelude
                        .with_of(cx.file, t)
                        .into_iter()
                        .map(|(w, _)| w)
                        .collect()
                })
                .unwrap_or_default(),
            with_at: p.ty().map_or(pn.range.end, |t| t.range().end),
            with_ranges: p
                .ty()
                .map(|t| {
                    cx.prelude
                        .with_of(cx.file, t)
                        .into_iter()
                        .map(|(_, r)| r)
                        .collect()
                })
                .unwrap_or_default(),
            default,
            held: None,
        });
    }
    if params.is_empty() {
        diags.push(call_sender(cx.prelude, &name.text, range));
    }
    Some(HandlerSig {
        event: event.clone(),
        event_id: BindingId(0),
        script: None,
        event_range: range,
        params,
        qualified: format!("{unit}.{event}"),
        member_index,
        rollback: None,
        action: None,
        source: None,
        every: None,
        interval: None,
        call_name: Some(name.text.clone()),
        ext: Default::default(),
    })
}

/// A request's first parameter is not who sent it: a value of the host's narrowed
/// handle type, named by the host's prelude.
fn call_sender(prelude: &HostPrelude, name: &str, at: TextRange) -> Diagnostic {
    let who = type_name(prelude, prelude.narrowed());
    let param = snake(&who);
    Diagnostic::error(
        "P0513",
        at,
        format!(
            "a request's first value is the {who} who sent it: `on request {name}({param}: {who}, …)`"
        ),
    )
}

/// The candidate nearest `word` by edit distance, if it is near enough to be a typo.
pub fn closest<'a>(word: &str, candidates: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut best: Option<(usize, &str)> = None;
    for c in candidates {
        let d = distance(word, c);
        // More than half of a short word changed is another word: `nil` isn't `n`.
        let near = d <= 2.max(word.len() / 3) && 2 * d <= word.len().max(c.len());
        if near && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, c));
        }
    }
    best.map(|(_, c)| c)
}

/// A name another language gives something Patina writes otherwise, met where a value
/// is wanted: what it is written as, when a word stands for it, and how to say it.
pub(crate) fn other_languages_name(word: &str) -> Option<(&'static str, &'static str)> {
    Some(match word {
        "null" | "nil" | "None" | "undefined" | "NULL" => {
            ("none", "a value that isn't there is `none`")
        }
        "True" | "TRUE" => ("true", "it is written `true`"),
        "False" | "FALSE" => ("false", "it is written `false`"),
        _ => return None,
    })
}

/// A function another language gives every program, which Patina writes otherwise: how.
pub(crate) fn other_languages_fn(word: &str) -> Option<&'static str> {
    Some(match word {
        "not" => "write `!` before what it turns round: `!a`",
        "len" | "length" | "size" | "count" => {
            "a string's length is `s.length`, and how many a list or a map holds is `xs.count`"
        }
        "str" | "string" | "tostring" | "to_string" => {
            "a value becomes text inside a string: `\"{n}\"`"
        }
        "int" => "a float becomes a whole number with `round(x)`, `floor(x)` or `ceil(x)`",
        "float" => "a whole number is taken as a float wherever one is wanted",
        "range" => "a range is `0 until n`, or `1..n` with its end",
        "clamp" => "keep `x` from `low` to `high` with `min(max(x, low), high)`",
        "sleep" | "delay" => "code waits where it stands: `wait 2s`",
        "println" | "printf" | "echo" | "log" => "a line for the log is `print(\"…\")`",
        _ => return None,
    })
}

/// How many letters are changed, added, left out, or swapped with the one beside them
/// between `a` and `b`.
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    // Three rows of the table: the row above the last one is what a swap comes from.
    let mut above: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let mut d = (last[j] + 1)
                .min(row[j - 1] + 1)
                .min(last[j - 1] + usize::from(a[i - 1] != b[j - 1]));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(above[j - 2] + 1);
            }
            row.push(d);
        }
        above = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}
