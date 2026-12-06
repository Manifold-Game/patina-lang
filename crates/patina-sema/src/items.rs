//! Item trees and signatures: what each file declares, without bodies. An edit inside
//! a body leaves its file's [`shape`](FileItems::shape) unchanged, so nothing that
//! depends only on signatures is recomputed (docs/compiler-architecture.md, "The
//! database").

use std::collections::BTreeMap;

use patina_host::{BindingId, FNV_OFFSET, fnv1a};
use patina_syntax::ast::{self, ExprKind, Member};
use patina_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, TextRange};

use crate::diag::Diagnostic;
use crate::prelude::HostPrelude;
use crate::ty::Ty;

/// Who a var's value is sent to [C4].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Audience {
    /// A plain `var`: the server only.
    Server,
    /// `sync`: everyone who can see the entity.
    Public,
    /// `sync(owner)`: the owning player.
    Owner,
    /// `sync(viewers)`: the players with a screen open on the entity (or the block's
    /// cell) [C4; the engine's `Audience::Viewers`].
    Viewers,
    /// `sync(Party)`: the owner and the players who share a team of that kind with
    /// the owner's player; on a team's own entity, its members [M6; the engine's
    /// `Audience::Team`]. The kind by its key's type id (FNV-1a of `base:party`), as
    /// the engine's `TeamKind` is.
    Team(u64),
}

impl Audience {
    /// The part suffix the engine names it by (host-api, "Components compile to parts"):
    /// a team kind's is `team-` and its type id in 16 hex digits.
    pub fn part_suffix(self) -> Option<String> {
        match self {
            Audience::Server => None,
            Audience::Public => Some("public".into()),
            Audience::Owner => Some("owner".into()),
            Audience::Viewers => Some("viewers".into()),
            Audience::Team(kind) => Some(format!("team-{kind:016x}")),
        }
    }

    /// The audience of `sync(Party)` for the team kind keyed `key` [M6].
    pub fn team(key: &str) -> Audience {
        Audience::Team(patina_host::fnv1a(key.as_bytes(), patina_host::FNV_OFFSET))
    }

    /// Whether every machine that sees the entity has the var (`sync`), or its
    /// owner's (`sync(owner)`): what client code may read [P6].
    pub fn client_readable(self) -> bool {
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
    /// The mod's own block definitions, by key [B2]: what its `block`s are typed
    /// from. A dependency's are not here: a block script serves only its own mod's
    /// blocks.
    blocks: BTreeMap<String, crate::blocks::BlockDef>,
    /// A dependency's block definitions, by key: what a block read as one of its
    /// types (`world.block_at(p, as: @base:farmland)`) is typed from [B6;
    /// blocks-1]. No script of this mod serves them.
    other_blocks: BTreeMap<String, crate::blocks::BlockDef>,
    /// The mod's own brains and state trees, by key [H2]: what its hooks are
    /// checked against, both ways. A dependency's are not here.
    brains: BTreeMap<String, crate::brains::BrainDef>,
    trees: BTreeMap<String, crate::brains::TreeDef>,
    /// The memory kinds the mod, its dependencies and the engine declare, by key
    /// [H6]: what `brain.recall` and `remember` are typed by.
    memory_kinds: BTreeMap<String, crate::brains::MemoryKindDef>,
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

    /// What one brain file holds: its brains and trees as the mod's own (each
    /// brain's activities also `activity` assets [H6]), its memory kinds (also
    /// `memory` assets).
    pub fn add_brain_data(&mut self, data: crate::brains::BrainData) {
        for b in data.brains {
            for a in &b.activities {
                self.add("activity", a.id.clone());
            }
            self.brains.insert(b.key.clone(), b);
        }
        for t in data.trees {
            self.trees.insert(t.key.clone(), t);
        }
        for k in data.memory_kinds {
            self.add_memory_kind(k);
        }
    }

    /// A memory kind, from any mod's data or the engine's; its key is a `memory`
    /// asset too.
    pub fn add_memory_kind(&mut self, def: crate::brains::MemoryKindDef) {
        self.add("memory", def.key.clone());
        self.memory_kinds.insert(def.key.clone(), def);
    }

    /// The mod's own brains, in key order.
    pub fn brains(&self) -> impl Iterator<Item = &crate::brains::BrainDef> {
        self.brains.values()
    }

    /// The mod's own brain `key`, as its file writes it.
    pub fn brain(&self, key: &str) -> Option<&crate::brains::BrainDef> {
        self.brains.get(key)
    }

    /// The mod's own state trees, in key order.
    pub fn trees(&self) -> impl Iterator<Item = &crate::brains::TreeDef> {
        self.trees.values()
    }

    /// The memory kind `key`, when one is declared.
    pub fn memory_kind(&self, key: &str) -> Option<&crate::brains::MemoryKindDef> {
        self.memory_kinds.get(key)
    }

    /// Every memory kind's value type, by key: how a backend writes and reads a
    /// memory of each [H6; creatures-1].
    pub fn memory_types(&self) -> BTreeMap<String, crate::brains::MemoryType> {
        self.memory_kinds
            .iter()
            .map(|(k, d)| (k.clone(), d.value.clone()))
            .collect()
    }
    /// A block definition of the mod's own; its key is a `block` asset too.
    pub fn add_block(&mut self, def: crate::blocks::BlockDef) {
        self.add("block", def.key.clone());
        self.blocks.insert(def.key.clone(), def);
    }

    /// The mod's own block definitions, in key order.
    pub fn blocks(&self) -> impl Iterator<Item = &crate::blocks::BlockDef> {
        self.blocks.values()
    }

    /// A dependency's block definition (`key` is also a `block`) [B6; blocks-1].
    pub fn add_other_block(&mut self, def: crate::blocks::BlockDef) {
        self.add("block", def.key.clone());
        self.other_blocks.insert(def.key.clone(), def);
    }

    /// The definition of block type `key`: the mod's own, else a dependency's.
    pub fn block_def(&self, key: &str) -> Option<&crate::blocks::BlockDef> {
        self.blocks.get(key).or_else(|| self.other_blocks.get(key))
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
        for def in other.blocks.values() {
            self.blocks.insert(def.key.clone(), def.clone());
        }
        for def in other.other_blocks.values() {
            self.other_blocks.insert(def.key.clone(), def.clone());
        }
        for def in other.brains.values() {
            self.brains.insert(def.key.clone(), def.clone());
        }
        for def in other.trees.values() {
            self.trees.insert(def.key.clone(), def.clone());
        }
        for def in other.memory_kinds.values() {
            self.memory_kinds.insert(def.key.clone(), def.clone());
        }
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

    /// Whether every player's body carries the mod's component `component`
    /// (`player_component` entries, from the archetype players join as) [C2].
    pub fn players_carry(&self, component: &str) -> bool {
        let snake = crate::predict::snake(component);
        self.iter().any(|(key, kind)| {
            kind == "player_component" && key.split_once(':').is_some_and(|(_, c)| c == snake)
        })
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
    /// `var hill: Zone? = none`: the component (the mod's or a dependency's) on the
    /// entity it keeps, and where its name is written [M1]. Kept as an `Entity?` is
    /// (`ty`), by the entity's lasting id, `none` once it is gone; code reads it as
    /// the component on that entity.
    pub held: Option<(String, TextRange)>,
}

/// `upgrade(old) { … }`: how a saved copy of the component from an older release
/// becomes this one [O5].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpgradeSig {
    /// The old record's name: `old`.
    pub old: String,
    pub old_range: TextRange,
    /// The `upgrade` keyword.
    pub keyword_range: TextRange,
    /// Its place among the component's members (for the body query).
    pub member_index: usize,
    /// The vars an upgrade can read from an older copy (`old.time_left`), each
    /// with the type it had in the newest earlier version that saved it. The build
    /// fills it from its shape ledger; empty until then.
    pub old_fields: Vec<(String, Ty)>,
    /// The old fields its body reads (`old.phase`), each once. The build fills it
    /// once the body is checked; empty until then [versioning-2].
    pub reads: Vec<String>,
}

/// A setting (`let` in a component): tuned per entity in the inspector, read by code.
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
    /// The components what it points at must carry, as written: `Enemy` of
    /// `let goblin: Prefab with Enemy`, and `Button` of `let lever: Button` (a placed
    /// thing that carries the mod's `Button`) [M1, C2].
    pub with: Vec<(String, TextRange)>,
    /// The type as it is written, when the setting points at a placed thing
    /// (`Marker`, `Button`): the name may be one of the mod's components, which only
    /// the whole mod can say ([`placed_things`]).
    pub named: Option<(String, TextRange)>,
    /// The written type is one of the mod's components (`let lever: Button`): a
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
    pub component: String,
    pub component_range: TextRange,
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

/// `pub amount Coins`: a conserved amount type of the mod [O7].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AmountSig {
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
    /// The components a `with` clause requires (`Player with CoinPurse`): the
    /// handler runs only for entities that have them [C2].
    pub with: Vec<String>,
    /// Where a `with` clause would go: the end of the written type, or of the name.
    pub with_at: u32,
    /// Where each of [`Self::with`]'s names is written.
    pub with_ranges: Vec<TextRange>,
    /// A request's value the sender may leave out: what it is then [rung 13].
    pub default: Option<Const>,
    /// `d: Door`: a parameter that takes one of the mod's components, the component
    /// on the entity a call passes, and where its name is written. Its `ty` is that
    /// component's ([`Ty::Remote`]), set for the whole mod by
    /// [`component_params`] [the owner's decision, 2026-12-05].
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
    /// A script event of the mod instead of a host one: the component that
    /// declares it and the event (`on hinge.opened` is `("Hinge", "opened")`).
    pub script: Option<(String, String)>,
    pub event_range: TextRange,
    pub params: Vec<HandlerParam>,
    /// `Counter.use`, or `LockedDoor.use(Player)` for a filtered one when the
    /// component has several: the handler's identity across edits.
    pub qualified: String,
    /// The handler's place among its component's members (for the body query).
    pub member_index: usize,
    /// `predicted on …`: it also runs on the presser's machine, at once; the
    /// `predicted` keyword's range [P2].
    pub predicted: Option<TextRange>,
    /// The input action it hears (`on press(@game:cast)`), by key [P1].
    pub action: Option<String>,
    /// The setting whose placed thing raises the event it hears
    /// (`on start_button.pressed`), by its index: the handler runs for that thing's
    /// event alone [T7].
    pub source: Option<usize>,
    /// `on every 0.5s`: a timer, and how often as it is written [T5]. Its code is a
    /// function of the component that waits and runs again ([`FnSig::timer`]), which
    /// this handler starts once for each entity; nothing else runs it.
    pub every: Option<String>,
    /// `on request sell(…)`: a request players send, by its name [A7]. Its first
    /// parameter is who sent it; the others are the values it carries.
    pub request: Option<String>,
    /// A block's `on every`: how the engine runs it, worked out from what it is
    /// written with [B4]. `None` for anything else, and for an interval this
    /// compiler could not work out (said where it is written).
    pub block_timer: Option<BlockTimer>,
}

/// How a block's timer runs, as the engine is told it [B4]: its intervals, and a
/// chance (a float's bits, so a signature stays comparable) worked out from the
/// numbers and settings it is written with, each setting's value its definition's,
/// else its default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockTimer {
    /// `on every 2s`: every block, each at its own place in the interval.
    Exact(Interval),
    /// `on every ~8min`: the same small chance every tick, averaging this.
    Memoryless(Interval),
    /// `on every 20t, chance: 0.05`: a roll each step.
    Chance { step: Interval, chance: u64 },
    /// `on every 6min..10min`: a wait drawn between the two.
    Range(Interval, Interval),
}

/// One interval of a block's timer [B4; blocks-1b]: a time, a count of ticks, or one
/// of the block's settings times a number, which the engine follows when the
/// setting changes (a data patch, a live edit of the definition).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Interval {
    /// Seconds (a float's bits).
    Secs(u64),
    /// Ticks (`20t`), at least one.
    Ticks(u32),
    /// `grow_time / 2`: the block's setting (its index among the block's settings)
    /// times `scale` (a float's bits), in seconds, or in ticks for a number times a
    /// count of ticks (`stages * 20t`). `now` is its value with the setting's
    /// value now (a float's bits): what an engine that can't follow a setting is
    /// told.
    Setting {
        setting: u16,
        scale: u64,
        ticks: bool,
        now: u64,
    },
}

impl Interval {
    /// The interval as the engine is told it when it can't follow a setting.
    pub fn fixed(self) -> Interval {
        match self {
            Interval::Setting {
                ticks: false, now, ..
            } => Interval::Secs(now),
            Interval::Setting {
                ticks: true, now, ..
            } => Interval::Ticks(f64::from_bits(now).round().max(1.0) as u32),
            x => x,
        }
    }

    /// Whether it is counted in ticks.
    pub fn in_ticks(self) -> bool {
        matches!(
            self,
            Interval::Ticks(_) | Interval::Setting { ticks: true, .. }
        )
    }

    /// Whether it follows a setting.
    pub fn follows_a_setting(self) -> bool {
        matches!(self, Interval::Setting { .. })
    }
}

impl BlockTimer {
    /// Its intervals.
    pub fn intervals(self) -> Vec<Interval> {
        match self {
            BlockTimer::Exact(x) | BlockTimer::Memoryless(x) => vec![x],
            BlockTimer::Chance { step, .. } => vec![step],
            BlockTimer::Range(lo, hi) => vec![lo, hi],
        }
    }

    /// The timer with each interval [`Interval::fixed`].
    pub fn fixed(self) -> BlockTimer {
        match self {
            BlockTimer::Exact(x) => BlockTimer::Exact(x.fixed()),
            BlockTimer::Memoryless(x) => BlockTimer::Memoryless(x.fixed()),
            BlockTimer::Chance { step, chance } => BlockTimer::Chance {
                step: step.fixed(),
                chance,
            },
            BlockTimer::Range(lo, hi) => BlockTimer::Range(lo.fixed(), hi.fixed()),
        }
    }
}

impl HandlerSig {
    /// How the engine and diagnostics name it: `FrostStaff.on press(@game:cast)`.
    pub fn display_name(&self, component: &str) -> String {
        match &self.action {
            Some(a) => format!("{component}.on {}(@{a})", self.event),
            None => format!("{component}.on {}", self.event),
        }
    }

    /// The handler's filter: the narrower type a parameter names (an engine
    /// event's first value, a gift's giver, or a value of one of the mod's own
    /// events, P0503).
    pub fn filter(&self) -> Option<Ty> {
        self.params.iter().find_map(|p| p.filter)
    }
}

/// A function of a component: `pub fn toggle()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnSig {
    pub name: String,
    pub name_range: TextRange,
    pub public: bool,
    /// `internal fn`: every component of its mod may call it, and no other mod;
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
    /// waits with it [M3]. Set for the whole mod by [`mark_waits`].
    pub waits: bool,
    /// Its body has a `wait` of its own.
    pub waits_itself: bool,
    /// The functions of the mod it calls, as written: `count_down` (its own
    /// component's) or `hinge.toggle` (a needed one's), for [`mark_waits`].
    pub calls: Vec<(Option<String>, String)>,
    /// The body of handler `i` of the component, when that handler's code may wait:
    /// the handler starts this function, which runs as a task [M2].
    pub of_handler: Option<usize>,
    /// Where its result's type is written (its name, when it gives nothing back).
    pub ret_range: TextRange,
    /// Its first `wait`, when its own code has one.
    pub wait_at: Option<TextRange>,
    /// `acts`: a struct's function offering a trait's function that may change the
    /// world [Q5]. Every other struct function computes only [H3].
    pub acts: bool,
    /// A trait's default, which this component did not write itself [X3]: the
    /// trait whose function `name` gives the code.
    pub default_of: Option<DefaultOf>,
    /// The code of an `on every` timer [T5], and how long its interval is now: what
    /// the engine's timer runs each time it is due. The index is of its handler.
    pub timer: Option<usize>,
    /// It gives the value of a var or a setting of its component and does nothing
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
    /// A dependency's function its surface marks safe in predicted code: its body
    /// does only what both machines answer [K3; base-lib-4]. The mod's own are
    /// judged by their bodies.
    pub predictable: Predictable,
}

/// Whether predicted code may call a dependency's function, on the caller's own
/// body ([`FnSig::predictable`]) [K3; base-lib-4].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Predictable {
    /// Only inside `server { }`.
    #[default]
    No,
    /// Anywhere in predicted code, called on the caller's own body.
    Yes,
    /// So, and given the caller's own body as its first parameter (an `extend`'s
    /// `self`, its receiver): it asks the press's reaction for something there
    /// (`start(…)` on `Motions`, `user.start_cooldown(…)`).
    OnFirst,
}

impl Predictable {
    /// The words a surface writes after the function's signature.
    pub fn mark(self) -> Option<&'static str> {
        match self {
            Predictable::No => None,
            Predictable::Yes => Some("// predicted"),
            Predictable::OnFirst => Some("// predicted on its first"),
        }
    }

    /// What a surface line's words say.
    pub fn of_line(line: &str) -> Predictable {
        if line.contains("// predicted on its first") {
            Predictable::OnFirst
        } else if line.contains("// predicted") {
            Predictable::Yes
        } else {
            Predictable::No
        }
    }
}

/// The call a held function makes ([`FnSig::held`]), on the entity it is given.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Held {
    /// A function of one of the mod's components on it: `foe.Enemy.mark()`.
    Component { component: String, func: String },
    /// A function the host gives it, through something it has (`PathFollower` of
    /// `foe.PathFollower.follow(road)`) or on itself (`foe.despawn()`).
    Host { part: Option<String>, func: String },
}

impl Held {
    /// The held function's name: `held#PathFollower.follow`.
    pub fn name(&self) -> String {
        match self {
            Held::Component { component, func } => format!("held#{component}.{func}"),
            Held::Host {
                part: Some(part),
                func,
            } => format!("held#{part}.{func}"),
            Held::Host { part: None, func } => format!("held#{func}"),
        }
    }
}

/// What a getter gives ([`FnSig::getter`]): a var or a setting of its component, by
/// its index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Got {
    Var(usize),
    Setting(usize),
    /// Not a getter: the function changes var `.0` by its one value, the way `.1`
    /// does (`None` sets it), for another component of its mod [C3].
    Set(usize, Option<crate::thir::BinOp>),
}

/// The start of the name of the hidden var a timer's paused call was kept in, when
/// a timer was a paused call (before the engine had timers of its own). No timer
/// has one now; a mod saved then may still have the field, and the reload check
/// says nothing of its going.
pub const TIMER_VAR: &str = "every__";

/// Where a default's code is: the file that declares its trait (a dependency's
/// surface, for a dependency's trait) and the trait's name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DefaultOf {
    pub file: String,
    pub trait_name: String,
}

/// What holds a set of functions: a component (the engine runs it on entities), or
/// a struct or an extended type, whose functions only compute and are reached
/// through a value (`pull.step(…)`, `entity.motion.pull(…)`). The checker and the
/// lowering treat each as a holder of functions; only components become parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Holder {
    #[default]
    Component,
    /// A struct's functions: the struct value is their `self` [A4].
    Struct(Ty),
    /// Functions added to a type with `extend`: the value is their `self`.
    Extend(Ty),
    /// A block type's behaviour [B1]: the engine runs it for one block at a time,
    /// which its code names `block`. It has no state of its own: its properties
    /// are its definition's [B2].
    Block,
    /// A brush [E1]: editor code that paints the world. Its settings are the
    /// stroke's options; it keeps no state and runs on no entity.
    Brush,
    /// A gizmo for a component [E1, E5]: editor code that draws handles on every
    /// entity with the component. Its code reads the component's settings and vars
    /// and its entity; it changes nothing but a setting, by a handle's drag.
    Gizmo,
    /// An item kind's behaviour [O6; items-1]: the engine runs it for one active
    /// stack at a time, which its code names `item`, held by `holder`. Its vars are
    /// per stack, kept in the mod's item components.
    Item,
    /// The functions and constants written at the top of one file [D4]: any of the
    /// mod's code calls and reads them by their bare names. Its functions take no
    /// `self` and run on no entity; its constants are its `consts`.
    Free,
}

/// What a stack merged from two holds of an item var [items-1, R2].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MergeRule {
    /// The value of the stack merged into.
    #[default]
    Keep,
    /// The count-weighted mean (a number).
    Mean,
    /// The smaller (a number).
    Min,
    /// The larger (a number).
    Max,
    /// Stacks whose values differ don't merge (a `sync var`).
    Equal,
}

impl MergeRule {
    pub fn word(self) -> &'static str {
        match self {
            MergeRule::Keep => "keep",
            MergeRule::Mean => "mean",
            MergeRule::Min => "min",
            MergeRule::Max => "max",
            MergeRule::Equal => "equal",
        }
    }
}

/// What an item's holder knows of it [O6; items-1].
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ItemSig {
    /// `item Lantern: Carried`: active anywhere in the holder's inventory.
    pub carried: bool,
    /// Each var's merge rule, by the var's index.
    pub merge: Vec<MergeRule>,
    /// The `item` word.
    pub keyword: TextRange,
}

impl Holder {
    /// The type of `self` in the holder's functions, if they have one.
    pub fn self_ty(self) -> Option<Ty> {
        match self {
            Holder::Component
            | Holder::Block
            | Holder::Brush
            | Holder::Gizmo
            | Holder::Item
            | Holder::Free => None,
            Holder::Struct(t) | Holder::Extend(t) => Some(t),
        }
    }
}

/// What a block's holder knows of its block type [B1, B2].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockSig {
    /// Its definition, when the mod has one for it.
    pub def: Option<crate::blocks::BlockDef>,
    /// Its type's key: its definition's, or, for a dependency's `pub block`, the key
    /// its surface names [X5]. What a found block is asked whether it is one by.
    pub key: Option<String>,
    /// The `block` word.
    pub keyword: TextRange,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentSig {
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
    /// What it is: a component, or a struct's or an extended type's functions.
    pub holder: Holder,
    /// `client component`: the `client` word, if written [P6].
    pub client: Option<TextRange>,
    /// The traits it says it offers (`component Conveyor: Freezable`), each by its
    /// index in the prelude's traits, with where it is named [X3].
    pub offers: Vec<(u16, TextRange)>,
    /// Whether it names a trait that isn't there (P0421): its functions' `acts`
    /// then can't be judged, so P0444 says nothing [trait-remainders].
    pub unknown_offers: bool,
    /// A block type's: its definition [B1, B2]. `None` for anything else.
    pub block: Option<BlockSig>,
    /// An item's [O6; items-1]. `None` for anything else.
    pub item: Option<ItemSig>,
    /// The mod's brains that name one of its members, by key [H2]: what its
    /// `brain.recall` and `remember` are checked against. Set for the whole mod by
    /// [`crate::brains::check_mod`].
    pub brains: Vec<String>,
    /// Each place a brain file names one of its members, in the files' order [H2].
    /// Set for the whole mod by [`crate::brains::check_mod`].
    pub hooks: Vec<crate::brains::HookUse>,
    /// Its events a brain hears (`Event([Script("spooked")])`, H6): each by its
    /// index in `events`, with the name as the brain file writes it, which the
    /// brain's signal is. Set for the whole mod by [`crate::brains::check_mod`].
    pub brain_events: Vec<(usize, String)>,
    /// `pub component`: another mod's brain file may name its `pub` functions
    /// [X4, H2].
    pub public: bool,
    /// A dependency's `pub component`, by that mod's id, as its surface declares it:
    /// its `pub` functions' signatures, which the mod's code calls on another
    /// entity through the host (X4). None for the mod's own.
    pub foreign: Option<String>,
    /// A dependency's component: the `internal fn`s its surface names (`// internal
    /// fn tell`), which its own mod calls and a dependent can't (P0230). Empty for
    /// the mod's own.
    pub internal_fns: Vec<String>,
    /// A gizmo's component, as written (`Hinge` of `gizmo for Hinge`) [E5]. Its
    /// settings and vars are the gizmo's to read, copied in for the whole mod by
    /// [`crate::editor::gizmo_targets`]. None for anything else.
    pub gizmo_for: Option<(String, TextRange)>,
    /// A glue mod's `extend dep.Component: Trait { … }`: the dependency's component
    /// it adds functions to, and offers the traits for [X3; crossmod-1 G]. Its
    /// holder is `Extend(Remote(c))` once [`glue_targets`] finds the component.
    pub glue_for: Option<Glue>,
    /// The constants written at the top of the file (`let`), for a [`Holder::Free`]
    /// [D4]. Each is its value, which code reads in place. Empty for anything else.
    pub consts: Vec<SettingSig>,
}

/// What a glue mod's `extend` names [X3; crossmod-1 G].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Glue {
    /// The component's name, and where it is written.
    pub name: String,
    pub at: TextRange,
    /// The dependency it is qualified by (`beltworks` of `beltworks.Conveyor`).
    pub module: Option<String>,
    /// The traits it offers for that component, as written.
    pub traits: Vec<(String, TextRange)>,
    /// The type key of the dependency's `pub block` it names, as that mod's surface
    /// names it, when it names a block type and not a component: its offers are
    /// declared under that type's offer id [X3; the owner's decision, 2026-12-05].
    /// Set by [`glue_targets`].
    pub block: Option<String>,
}

impl ComponentSig {
    /// Its name in its own mod: `Conveyor` of a dependency's component the mod holds
    /// as `beltworks.Conveyor` ([`HostPrelude::dep_components`]) [X1].
    pub fn local_name(&self) -> &str {
        match &self.foreign {
            Some(_) => self.name.rsplit('.').next().unwrap_or(&self.name),
            None => &self.name,
        }
    }
    /// A component the engine runs on entities (not a struct's functions).
    pub fn is_component(&self) -> bool {
        self.holder == Holder::Component
    }
    /// A block type's behaviour [B1].
    pub fn is_block(&self) -> bool {
        self.holder == Holder::Block
    }
    /// An item kind's behaviour [O6; items-1].
    pub fn is_item(&self) -> bool {
        self.holder == Holder::Item
    }
    /// A brush [E1].
    pub fn is_brush(&self) -> bool {
        self.holder == Holder::Brush
    }
    /// A gizmo for a component [E5].
    pub fn is_gizmo(&self) -> bool {
        self.holder == Holder::Gizmo
    }
    /// A file's top-level functions and constants [D4].
    pub fn is_free(&self) -> bool {
        self.holder == Holder::Free
    }
    /// The top-level constant `name` [D4].
    pub fn constant(&self, name: &str) -> Option<&SettingSig> {
        self.consts.iter().find(|s| s.name == name)
    }
    /// Editor code: a brush or a gizmo [E1]. It runs in the editor only.
    pub fn is_editor(&self) -> bool {
        self.is_brush() || self.is_gizmo()
    }
    /// What the engine runs: a component or a block, each with handlers and an
    /// offer table of its own.
    pub fn runs(&self) -> bool {
        self.is_component() || self.is_block()
    }
    /// The property `name` of a block's definition, with its index there.
    pub fn property(&self, name: &str) -> Option<(usize, &crate::blocks::PropDef)> {
        self.block.as_ref()?.def.as_ref()?.prop(name)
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
    pub components: Vec<ComponentSig>,
    pub amounts: Vec<AmountSig>,
    pub diagnostics: Vec<Diagnostic>,
}

impl FileItems {
    /// A hash of the items' shape: names, types, audiences, starting values, handler
    /// and function headers. Ranges and bodies are left out.
    pub fn shape(&self) -> u64 {
        let mut h = FNV_OFFSET;
        let mut put = |s: &str| h = fnv1a(s.as_bytes(), fnv1a(b"\x1f", h));
        for a in &self.amounts {
            put(&format!("amount {} {}", a.name, a.public));
        }
        for c in &self.components {
            put("component");
            put(&c.name);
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
                put(&format!("needs {} {}", n.name, n.component));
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
                put(&format!("{:?} {}", hd.script, hd.predicted.is_some()));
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

fn is_capitalized(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

/// What the items stage reads besides the file: the host's surface and the assets.
pub struct ItemCx<'a> {
    pub prelude: &'a HostPrelude,
    pub assets: &'a Assets,
    pub src: &'a str,
    /// The mod's amount types, from every file (`pub amount Coins`), by index.
    pub amounts: &'a [String],
    /// The file being read: what its `import`s name is its own [X1].
    pub file: &'a str,
}

impl ItemCx<'_> {
    /// A written type, `T?` included: `None` (reported) when it names nothing.
    pub fn type_ref(&self, t: ast::TypeRef<'_>, diags: &mut Vec<Diagnostic>) -> Option<Ty> {
        written_type_in(self.prelude, self.file, self.amounts, t, diags).filter(|ty| !ty.is_error())
    }

    /// A type named in source: a built-in, the prelude's, or one of the mod's amounts.
    pub fn ty(&self, name: &str) -> Option<Ty> {
        self.prelude.ty(name).or_else(|| {
            self.amounts
                .iter()
                .position(|a| a == name)
                .map(|i| Ty::Amount(i as u16))
        })
    }
}

/// The amount types a file declares, before anything else is read: every file's
/// items see every amount of the mod.
pub fn amounts_of(tree: &SyntaxNode) -> Vec<String> {
    ast::SourceFile::cast(tree)
        .map(|sf| {
            sf.amounts()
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
/// [`spawned_names`]): the spawn's own local, an `Entity` parameter of a function of
/// the component that one of them is handed to, an `Entity` var one is put in. So a
/// helper never handed a spawned entity (`start_for(user: Entity)`) costs nothing.
/// The callee must give nothing back, wait for nothing and not be able to fail, or
/// there is no such function and the call fails where it is made when the entity is
/// still to come.
pub fn held_calls(
    files: &[(&str, &SyntaxNode)],
    prelude: &HostPrelude,
    components: &mut [ComponentSig],
) {
    // What each component calls that way, and each call's arguments: by the label
    // each is written with (none for the first, which is taken by its place).
    type Labels = Vec<Option<String>>;
    let mut found: Vec<(String, Held, Vec<Labels>)> = Vec::new();
    for (path, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for c in sf.components() {
            let Some(owner) = c.name() else { continue };
            if !components
                .iter()
                .any(|x| x.name == owner.text && x.file == *path)
            {
                continue;
            }
            for (body, holders) in spawned_names(c) {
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
                            if components
                                .iter()
                                .any(|x| x.is_component() && x.name == part.text)
                            {
                                Held::Component {
                                    component: part.text.clone(),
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
            Held::Component { component, func } => components
                .iter()
                .find(|c| c.is_component() && c.name == *component)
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
                        .member(Ty::Entity, part)
                        .filter(|_| host_part(prelude, part))
                        .map(|m| m.result),
                    None => Some(Ty::Entity),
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
        let Some(c) = components.iter_mut().find(|c| c.name == owner) else {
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
        let mut all = vec![param("on#".to_string(), Ty::Entity)];
        all.extend(params.into_iter().map(|(n, ty, _)| param(n, ty)));
        let qualified = format!("{}.{name}", c.name);
        c.fns.push(FnSig {
            predictable: Predictable::No,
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

/// Each body of a component, with the names in it that may hold an entity spawned
/// in this run, by how the code is written [patina-1.0.md 167]: a local bound to
/// what `world.spawn` gave; an `Entity` parameter of a function of the component
/// that some call in the component hands one of these names to (by position or by
/// label, through any number of such calls); an `Entity` var one of them is set to
/// (`made = foe`). A predicted handler's names count too: it can spawn only in
/// `server { }`, and the checker holds nothing outside it.
fn spawned_names<'a>(c: ast::Component<'a>) -> Vec<(&'a SyntaxNode, Vec<&'a str>)> {
    // An entity's type as written: `Entity` or `Entity with …`, not optional.
    let entity = |t: Option<ast::TypeRef<'_>>| {
        t.is_some_and(|t| !t.optional() && t.name().is_some_and(|n| n.text == "Entity"))
    };
    // The component's `Entity` vars.
    let vars: Vec<&str> = c
        .members()
        .filter_map(|m| match m {
            Member::Var(v) if entity(v.ty()) => v.name().map(|n| n.text.as_str()),
            _ => None,
        })
        .collect();
    // Each body: its function's name and parameters (name, whether an `Entity`),
    // and the locals it binds to a spawn.
    struct Body<'a> {
        node: &'a SyntaxNode,
        func: Option<&'a str>,
        params: Vec<(&'a str, bool)>,
        spawned: Vec<&'a str>,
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
        let mut spawned = Vec::new();
        for n in node.descendants() {
            let Some(l) = ast::LetStmt::cast(n) else {
                continue;
            };
            let is_spawn = l.init().is_some_and(|e| {
                matches!(e.kind(), ExprKind::Call { callee: Some(c), .. }
                    if matches!(c.kind(), ExprKind::Field { base: Some(b), name: Some(n) }
                        if n.text == "spawn"
                            && matches!(b.kind(), ExprKind::Name(w) if w.text == "world")))
            });
            if let (true, Some(name)) = (is_spawn, l.name()) {
                spawned.push(name.text.as_str());
            }
        }
        bodies.push(Body {
            node,
            func,
            params,
            spawned,
        });
    }
    // To a fixed point: the parameters (function, name) and vars handed a name that
    // may hold one.
    let mut params: Vec<(&str, &str)> = Vec::new();
    let mut held_vars: Vec<&str> = Vec::new();
    let holders = |b: &Body<'a>, params: &[(&str, &str)], held_vars: &[&'a str]| -> Vec<&'a str> {
        let mut out = b.spawned.clone();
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

/// A function for each var and setting of a component that code reads on another
/// entity (`foe.Health.current`): the read is a call of it, as any call onto
/// another entity's component is [C3]. Found by how the mod's code is written (a name, a
/// component's name, one of its vars), in every file: a read no body turns out to
/// make costs one small function nobody calls.
pub fn remote_reads(files: &[&SyntaxNode], components: &mut [ComponentSig]) {
    let mut read: Vec<(String, String)> = Vec::new();
    // A `pub var` of a `pub` component is read by other mods: its function is made
    // whether or not this mod reads it [K2b; the owner, 2026-11-20]. A dependency's
    // component lists only those.
    for tree in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for c in sf.components() {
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
    for c in components.iter().filter(|c| c.foreign.is_some()) {
        let settings = c.settings.iter().filter(|s| s.public).map(|s| &s.name);
        for v in c.vars.iter().map(|v| &v.name).chain(settings) {
            let pair = (c.name.clone(), v.clone());
            if !read.contains(&pair) {
                read.push(pair);
            }
        }
    }
    // What a component reads of one it needs by the name it gave it (`belt.load`),
    // and the `pub var`s other components of the mod change (`player.Wallet.coins
    // += 1`, `wallet.coins = 0`) [C3, X4].
    let mut written: Vec<(String, String, Option<crate::thir::BinOp>)> = Vec::new();
    for tree in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        let holders = sf
            .components()
            .map(|c| (c.name(), c.syntax()))
            .chain(sf.blocks().map(|b| (b.name(), b.syntax())))
            .chain(sf.item_kinds().map(|i| (i.name(), i.syntax())));
        for (holder, node) in holders {
            let needs: Vec<(String, String)> = holder
                .and_then(|h| {
                    components
                        .iter()
                        .find(|c| c.foreign.is_none() && c.name == h.text)
                })
                .map(|c| {
                    c.needs
                        .iter()
                        .map(|n| (n.name.clone(), n.component.clone()))
                        .collect()
                })
                .unwrap_or_default();
            let needed = |base: ast::Expr<'_>| match base.kind() {
                ExprKind::Name(t) => needs
                    .iter()
                    .find(|(n, _)| *n == t.text)
                    .map(|(_, c)| c.clone()),
                ExprKind::Field {
                    name: Some(component),
                    ..
                } => Some(component.text.clone()),
                _ => None,
            };
            for d in node.descendants() {
                if let Some(e) = ast::Expr::cast(d)
                    && let ExprKind::Field {
                        base: Some(base),
                        name: Some(member),
                    } = e.kind()
                    && matches!(base.kind(), ExprKind::Name(_))
                    && let Some(component) = needed(base)
                {
                    let pair = (component, member.text.clone());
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
                    && let Some(component) = needed(base)
                    && let Some(op) = a.op().and_then(|o| set_op(&o.text))
                {
                    let w = (component, var.text.clone(), op);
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
                name: Some(component),
                ..
            }
            | ExprKind::OptField {
                name: Some(component),
                ..
            }) = base.kind()
            else {
                continue;
            };
            let pair = (component.text.clone(), var.text.clone());
            if !read.contains(&pair) {
                read.push(pair);
            }
        }
    }
    // What a function reads and changes of a component it takes (`fn take(d: Door)`,
    // then `d.opens`), by the parameter's name [the owner's decision, 2026-12-05]: a
    // name that is no component's makes nothing.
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
            let component = |base: ast::Expr<'_>| match base.kind() {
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
                    && let Some(c) = component(base)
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
                    && let Some(c) = component(base)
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
    for c in components.iter_mut().filter(|c| c.is_component()) {
        for (_, var) in read.iter().filter(|(component, _)| *component == c.name) {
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
                Ty::Amount(_) => Ty::Int,
                other => other,
            };
            c.fns.push(FnSig {
                predictable: Predictable::No,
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
    // A `pub var` another component of its mod changes: a function of its own
    // component that changes it, one for each way it is changed (`=`, `+=`, …), as
    // its own code would [C3]. Another mod's code never does (X4).
    for c in components
        .iter_mut()
        .filter(|c| c.is_component() && c.foreign.is_none())
    {
        for (_, var, op) in written
            .iter()
            .filter(|(component, ..)| *component == c.name)
        {
            let Some((i, v)) = c.var(var) else { continue };
            if !v.public || v.ty.is_error() || matches!(v.ty, Ty::Amount(_)) {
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
                predictable: Predictable::No,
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

/// The name of the function that changes a `pub var` for another component of its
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
/// trait, marked so no component's name can be it [X3; crossmod-1 E1].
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
/// the event (another component's, in another file), so the handlers' parameters
/// get their types here, and so do the functions the waiting ones became.
pub fn event_values(
    prelude: &HostPrelude,
    components: &mut [ComponentSig],
) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    let traits: Vec<&str> = prelude.traits.iter().map(|t| t.name.as_str()).collect();
    // Each event: whose it is, its name, and the values it carries.
    type Declared = (String, String, Vec<(String, Ty)>, bool);
    let declared: Vec<Declared> = components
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
    for c in components.iter_mut() {
        let file = c.file.clone();
        let client = c.client.is_some();
        for hi in 0..c.handlers.len() {
            let h = &mut c.handlers[hi];
            let Some((owner, event)) = h.script.clone() else {
                continue;
            };
            // Client code hears an event only on the machines it reaches: a `sync`
            // event of a component it needs [C9].
            if client
                && declared
                    .iter()
                    .any(|(o, e, _, synced)| *o == owner && *e == event && !synced)
            {
                out.push((
                    file.clone(),
                    Diagnostic::error(
                        "P0853",
                        h.event_range,
                        format!("`{owner}.{event}` stays on the server: client code hears an event marked `sync`"),
                    )
                    .help(format!("declare it `sync event {event}` in `{owner}` for players' machines to hear it")),
                ));
                for p in &mut h.params {
                    p.ty = Ty::Error;
                }
                continue;
            }
            // A trait's event gives the thing that raised it [crossmod-1 E1]. It is
            // raised on the server.
            let of_trait = owner_trait(&owner).and_then(|t| traits.iter().rposition(|x| *x == t));
            if client && of_trait.is_some() {
                out.push((
                    file.clone(),
                    Diagnostic::error(
                        "P0853",
                        h.event_range,
                        format!(
                            "`{}` stays on the server: client code hears an event marked `sync`",
                            h.event
                        ),
                    )
                    .help("hear a trait's event in server code"),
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
                        Diagnostic::error(
                            "P0502",
                            p.name_range,
                            format!(
                                "`{event_name}` gives {} value(s); there is nothing for `{}`",
                                gives.len(),
                                p.name
                            ),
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
                if p.ty == Ty::Player && *ty == Ty::Entity && !client {
                    p.filter = Some(Ty::Player);
                    continue;
                }
                p.filter = None;
                if p.ty != Ty::None && p.ty != *ty && !p.ty.is_error() && !ty.is_error() {
                    let narrowing = p.ty == Ty::Player && *ty == Ty::Entity;
                    let help = narrowing.then_some(
                        "client code takes a `sync` event's values as the event gives them: write `Entity`, and match the value for a player",
                    );
                    let d = Diagnostic::error(
                        "P0503",
                        p.name_range,
                        format!(
                            "`{event_name}`'s {value} is {}, so it can't be {}",
                            ty.a(),
                            p.ty.a()
                        ),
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
            // entity that has the component: the handler is told which thing raised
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

/// Which settings point at a placed thing that carries one of the mod's components
/// (`let lever: Button`): only the whole mod knows its components' names. In the
/// mod's code a component's name wins over one of the engine's types [X1], so
/// `let m: Marker` beside the mod's own `component Marker` is one of those too.
///
/// A dependency's component counts too (`let hill: Zone` of base-logic's `Zone`), and
/// a component's name wins over an engine type's there as well: the setting is a
/// placed thing (a `Marker`), whose members are the component's [K2d; base-lib-4].
pub fn placed_things(prelude: &HostPrelude, components: &mut [ComponentSig]) {
    let names: Vec<String> = components
        .iter()
        .filter(|c| c.is_component())
        .map(|c| c.name.clone())
        .collect();
    let marker = prelude.host_ty("Marker");
    for c in components {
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

/// Which functions of the mod wait: those with a `wait`, and their callers [M3].
pub fn mark_waits(components: &mut [ComponentSig]) {
    for c in components.iter_mut() {
        for f in &mut c.fns {
            f.waits = f.waits_itself;
        }
    }
    loop {
        let mut changed = false;
        for ci in 0..components.len() {
            for fi in 0..components[ci].fns.len() {
                if components[ci].fns[fi].waits {
                    continue;
                }
                let calls = components[ci].fns[fi].calls.clone();
                let waits = calls.iter().any(|(need, name)| {
                    let target = match need {
                        None => Some(ci),
                        Some(n) => components[ci]
                            .need(n)
                            .and_then(|(_, nd)| {
                                components.iter().position(|x| x.name == nd.component)
                            })
                            // Not a need: a component by its name, called on another
                            // entity [M3; patina-1.0.md 166].
                            .or_else(|| {
                                components
                                    .iter()
                                    .position(|x| x.is_component() && x.name == *n)
                            }),
                    };
                    target.is_some_and(|t| {
                        components[t].fns.iter().any(|g| g.name == *name && g.waits)
                    })
                });
                if waits {
                    components[ci].fns[fi].waits = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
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
/// component and keeps in a hidden var, `task#…`. While that var holds a task the
/// timer's runs skip; the task system lets it go when the task ends, however it
/// ends. The timer's run itself waits for nothing. Run after [`mark_waits`].
pub fn waiting_timers(components: &mut [ComponentSig]) {
    for c in components.iter_mut() {
        if c.is_block() {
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
                    predictable: Predictable::No,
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
                    audience: Audience::Server,
                    init: Const::None,
                    was: Vec::new(),
                    public: false,
                    held: None,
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

/// What a body does that matters to its signature: whether it has a `wait` of its
/// own, and the functions of the mod it calls (a `start f()` is not a call: it runs
/// alongside).
fn body_calls(body: &SyntaxNode) -> (bool, Vec<(Option<String>, String)>) {
    let mut waits = false;
    let mut calls = Vec::new();
    fn walk(n: &SyntaxNode, waits: &mut bool, calls: &mut Vec<(Option<String>, String)>) {
        match n.kind {
            SyntaxKind::WaitExpr => *waits = true,
            SyntaxKind::StartExpr => return,
            SyntaxKind::CallExpr => {
                if let Some(e) = ast::Expr::cast(n)
                    && let ExprKind::Call {
                        callee: Some(c), ..
                    } = e.kind()
                {
                    match c.kind() {
                        ExprKind::Name(t) => calls.push((None, t.text.clone())),
                        ExprKind::Field {
                            base: Some(b),
                            name: Some(m),
                        } => match b.kind() {
                            ExprKind::Name(t) => calls.push((Some(t.text.clone()), m.text.clone())),
                            // A call on another entity's component (`bell.Bell.toll()`),
                            // by the component's name: one that waits makes this
                            // function wait with it [M3; patina-1.0.md 166].
                            ExprKind::Field {
                                base: Some(_),
                                name: Some(c),
                            } => calls.push((Some(c.text.clone()), m.text.clone())),
                            _ => {}
                        },
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        for c in n.nodes() {
            walk(c, waits, calls);
        }
    }
    walk(body, &mut waits, &mut calls);
    calls.sort();
    calls.dedup();
    (waits, calls)
}

/// The item tree and signatures of one parsed file.
/// `sum` goes on an enum case's value, which a raise sums (`picked_up(kind: Item,
/// sum amount: int)`), and nowhere else [rung 13, E4].
/// `..` before a parameter's type (`values: ..int`, any number of them) goes on a
/// function of the mod's own components and structs: not on a handler, an event, a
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
        "only a function of the mod's components and structs takes any number of values",
    )
    .help("a handler, an event, a request, an enum's case or a trait's function takes each value by name")
}

fn sum_outside_cases(node: &SyntaxNode, in_case: bool, diags: &mut Vec<Diagnostic>) {
    use patina_syntax::SyntaxKind as K;
    let in_case = in_case || node.kind == K::EnumCase;
    for child in node.nodes() {
        if !in_case
            && let Some(p) = ast::Param::cast(child)
            && let Some(word) = p.sum()
        {
            diags.push(
                Diagnostic::error(
                    "P0496",
                    word.range,
                    "`sum` goes on a value of an enum's case, which equal raises in a tick add up",
                )
                .help("take `sum` off; write it in the enum: `picked_up(kind: Item, sum amount: int)`"),
            );
        }
        sum_outside_cases(child, in_case, diags);
    }
}

pub fn file_items(file: &str, tree: &SyntaxNode, cx: &ItemCx<'_>) -> FileItems {
    let mut out = FileItems::default();
    let Some(sf) = ast::SourceFile::cast(tree) else {
        return out;
    };
    sum_outside_cases(tree, false, &mut out.diagnostics);
    rest_outside_fns(tree, false, &mut out.diagnostics);
    // Types are Capitalized and values lowercase, everywhere a name is declared
    // [C8]: the types and what they hold here, a component's members below, a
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
    for a in sf.amounts() {
        let Some(name) = a.name() else { continue };
        type_name_check("amount", name, &mut out.diagnostics);
        out.amounts.push(AmountSig {
            name: name.text.clone(),
            name_range: name.range,
            public: a.is_pub(),
        });
    }
    // Components, blocks [B1], brushes and gizmos [E1, E5]: each is read as a
    // component is, and what one may not have is said where it is written.
    struct Runs<'t> {
        name: Option<&'t SyntaxToken>,
        traits: Vec<&'t SyntaxToken>,
        members: Vec<Member<'t>>,
        client: Option<TextRange>,
        block: Option<ast::BlockItem<'t>>,
        item: Option<ast::ItemItem<'t>>,
        holder: Holder,
        /// A gizmo's component, as written, and where.
        gizmo_for: Option<(String, TextRange)>,
        /// The `brush` or `gizmo` word, where what is said of the item points.
        keyword: Option<TextRange>,
        public: bool,
    }
    let editor_word = |modifier: Option<&SyntaxToken>, word: &str, diags: &mut Vec<Diagnostic>| {
        if let Some(m) = modifier {
            diags.push(
                Diagnostic::error(
                    "P0930",
                    m.range,
                    format!("a `{word}` is editor code: it takes no `{}`", m.text),
                )
                .help("editor code runs in the editor only, for players with the editor permission")
                .fix(format!("Remove {}", m.text), m.range, String::new()),
            );
        }
    };
    for b in sf.brushes() {
        editor_word(b.modifier(), "brush", &mut out.diagnostics);
        if let Some(t) = b.traits().first() {
            out.diagnostics.push(Diagnostic::error(
                "P0931",
                t.range,
                "a brush offers no traits: its code runs in the editor, on no entity",
            ));
        }
    }
    for g in sf.gizmos() {
        editor_word(g.modifier(), "gizmo", &mut out.diagnostics);
    }
    let runs = sf
        .components()
        .map(|c| Runs {
            name: c.name(),
            traits: c.traits(),
            members: c.members().collect(),
            client: c.client().map(|t| t.range),
            block: None,
            item: None,
            holder: Holder::Component,
            gizmo_for: None,
            keyword: None,
            public: c.is_pub(),
        })
        .chain(sf.blocks().map(|b| Runs {
            name: b.name(),
            traits: b.traits(),
            members: b.members().collect(),
            client: None,
            block: Some(b),
            item: None,
            holder: Holder::Block,
            gizmo_for: None,
            keyword: None,
            public: b.is_pub(),
        }))
        .chain(sf.item_kinds().map(|i| Runs {
            name: i.name(),
            traits: i.traits(),
            members: i.members().collect(),
            client: None,
            block: None,
            item: Some(i),
            holder: Holder::Item,
            gizmo_for: None,
            keyword: i.keyword().map(|t| t.range),
            public: false,
        }))
        .chain(sf.brushes().map(|b| Runs {
            name: b.name(),
            traits: Vec::new(),
            members: b.members().collect(),
            client: None,
            block: None,
            item: None,
            holder: Holder::Brush,
            gizmo_for: None,
            keyword: b.keyword().map(|t| t.range),
            public: false,
        }))
        .chain(sf.gizmos().filter_map(|g| {
            // `gizmo for Hinge`: a type the parser read, else nothing to check.
            let target = g.target()?;
            if let Some(q) = target.qualifier() {
                out.diagnostics.push(Diagnostic::error(
                    "P0945",
                    q.range,
                    "a gizmo for another mod's component isn't built in this compiler yet",
                ));
                return None;
            }
            let t = target.name()?;
            Some(Runs {
                name: Some(t),
                traits: Vec::new(),
                members: g.members().collect(),
                client: None,
                block: None,
                item: None,
                holder: Holder::Gizmo,
                gizmo_for: Some((t.text.clone(), t.range)),
                keyword: g.keyword().map(|k| k.range),
                public: false,
            })
        }))
        .collect::<Vec<_>>();
    for comp in runs {
        let Some(name) = comp.name else { continue };
        let holder = comp.holder;
        // A gizmo is named for its component: `gizmo for Hinge`, a name no type
        // or value can have.
        let sig_name = match &comp.gizmo_for {
            Some((target, _)) => format!("gizmo for {target}"),
            None => {
                type_name_check(
                    match holder {
                        Holder::Block => "block",
                        Holder::Brush => "brush",
                        Holder::Item => "item",
                        _ => "component",
                    },
                    name,
                    &mut out.diagnostics,
                );
                name.text.clone()
            }
        };
        let mut sig = ComponentSig {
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
            client: comp.client,
            offers: Vec::new(),
            unknown_offers: false,
            block: comp
                .block
                .map(|b| crate::blocks::block_sig(b, name, cx, &mut out.diagnostics)),
            item: comp.item.map(|i| ItemSig {
                carried: false,
                merge: Vec::new(),
                keyword: i.keyword().map_or(name.range, |k| k.range),
            }),
            brains: Vec::new(),
            hooks: Vec::new(),
            brain_events: Vec::new(),
            public: comp.public,
            foreign: None,
            internal_fns: Vec::new(),
            gizmo_for: comp.gizmo_for.clone(),
            glue_for: None,
            consts: Vec::new(),
        };
        // An item's `Carried` is no trait: where it is active [O6; items-1]. The
        // traits an item offers are offered on its stacks [items-1, R12.5]. It
        // takes no `pub` or `client`.
        let mut traits = comp.traits.clone();
        if let Some(item) = sig.item.as_mut() {
            if let Some(i) = traits.iter().position(|t| t.text == "Carried") {
                item.carried = true;
                traits.remove(i);
            }
            if let Some(m) = comp.item.and_then(|i| i.modifier()) {
                out.diagnostics.push(
                    Diagnostic::error("P0881", m.range, format!("an item takes no `{}`", m.text))
                        .help("an item's code runs on the server, for its kind's stacks")
                        .fix(format!("Remove {}", m.text), m.range, String::new()),
                );
            }
        }
        // What it says it offers [X3]. A trait's events are the offerer's own.
        for t in traits.iter().copied() {
            match cx.prelude.trait_named(&t.text).map(usize::from) {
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
            match *member {
                // Editor code keeps nothing and runs on no entity of its own: a
                // brush has settings (its stroke's options), `on stroke`, `fn cell`
                // and functions; a gizmo `on draw` and functions, and reads its
                // component's settings and vars [E1 to E6].
                Member::Var(_) | Member::Needs(_) | Member::Event(_) | Member::Upgrade(_)
                    if sig.is_editor() =>
                {
                    out.diagnostics
                        .push(editor_member(&sig, *member, comp.keyword));
                }
                Member::Setting(_) if sig.is_gizmo() => {
                    out.diagnostics
                        .push(editor_member(&sig, *member, comp.keyword));
                }
                // An item keeps no `needs` or events of its own [items-1]. Its
                // `upgrade(old)` runs where a stack's values saved by an older
                // release migrate (R12.1).
                Member::Needs(_) | Member::Event(_) if sig.is_item() => {
                    out.diagnostics.push(item_member(*member));
                }
                // A block's state is its definition's [B2]; a component it needs is
                // kept on its cell (B3; checked in [`crate::blocks::needs_on_blocks`]).
                Member::Var(v) if sig.is_block() => {
                    out.diagnostics
                        .push(crate::blocks::var_in_block(v, &sig, cx.src));
                }
                // A member whose declaration is a mistake (reported) stays declared,
                // of no type, so that each use of it is not one more error.
                Member::Var(v) => {
                    match var_sig(v, cx, sig.client.is_some(), &mut out.diagnostics) {
                        Some(var) => {
                            // An item's vars go where its stack goes: to everyone who
                            // sees it, or to its holder [O6]. Neither a screen nor a
                            // team is about an item [C4, M6].
                            if (sig.is_item() || sig.client.is_some())
                                && matches!(var.audience, Audience::Viewers | Audience::Team(_))
                                && let Some(s) = v.sync()
                            {
                                out.diagnostics.push(
                                    Diagnostic::error(
                                        "P0406",
                                        s.range,
                                        format!(
                                            "{} var is `sync` or `sync(owner)`: no screen and no team is about {}",
                                            if sig.is_item() { "an item's" } else { "client code's" },
                                            if sig.is_item() { "an item" } else { "one machine's state" }
                                        ),
                                    )
                                    .help("write `sync var` or `sync(owner) var`"),
                                );
                            }
                            if let Some(item) = sig.item.as_mut() {
                                item.merge.push(item_var(
                                    v,
                                    &var,
                                    cx.prelude,
                                    &mut out.diagnostics,
                                ));
                            } else if let Some(at) = v.merge_clause() {
                                out.diagnostics.push(
                                    Diagnostic::error("P0879", at, "`merge` is for an item's vars")
                                        .help("it says what a stack merged from two holds")
                                        .fix("Remove the merge rule", at, String::new()),
                                );
                            }
                            sig.vars.push(var)
                        }
                        None => {
                            if let (Some(item), Some(_)) = (sig.item.as_mut(), v.name()) {
                                item.merge.push(MergeRule::Keep);
                            }
                            sig.vars.extend(v.name().map(|n| VarSig {
                                name: n.text.clone(),
                                name_range: n.range,
                                ty: Ty::Error,
                                audience: Audience::Server,
                                init: Const::Int(0),
                                was: Vec::new(),
                                public: false,
                                held: None,
                            }))
                        }
                    }
                }
                Member::Setting(s) => match setting_sig(s, cx, &mut out.diagnostics) {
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
                },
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
                            component: cx.prelude.component_name(
                                cx.file,
                                n.ty().and_then(|t| t.qualifier()).map(|q| q.text.as_str()),
                                &ty.text,
                            ),
                            component_range: ty.range,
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
                                        .help("an event says what each value it carries is: `by: Entity`"),
                                    );
                                    None
                                }
                            };
                            let ty = ty.unwrap_or(Ty::Error);
                            // What an event carries is sent as a call's values are.
                            if !cx.prelude.carries(ty) || ty == Ty::Unit {
                                out.diagnostics.push(Diagnostic::error(
                                    "P0511",
                                    p.ty().map_or(pn.range, |t| t.range()),
                                    format!(
                                        "an event can't carry {} in this compiler yet",
                                        a_type(cx.prelude, ty)
                                    ),
                                ));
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
                        let synced = e.sync().map(|s| match s.audience.as_deref() {
                            None => Audience::Public,
                            Some("owner") => Audience::Owner,
                            Some(other) => {
                                out.diagnostics.push(
                                    Diagnostic::error(
                                        "P0406",
                                        s.range,
                                        format!("`sync({other})` isn't supported for an event by this compiler yet"),
                                    )
                                    .help("use `sync` (everyone who can see it) or `sync(owner)`"),
                                );
                                Audience::Public
                            }
                        });
                        if let (Some(_), Some(s)) = (synced, e.sync()) {
                            if sig.is_block() {
                                out.diagnostics.push(Diagnostic::error(
                                    "P0406",
                                    s.range,
                                    "a block's events stay on the server: a block has no entity players' machines know",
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
                                                "a `sync` event carries values players' machines can read: `{pn}` is {}",
                                                a_type(cx.prelude, *ty)
                                            ),
                                        )
                                        .help("carry numbers, text, enum cases or places; keep the rest in a `sync var`"),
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
        // trait says they carry [X3; trait events, 2026-12-04]. One the component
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
                    if let Some(mut hs) =
                        handler_sig(&sig, &named, h, member_index, cx, &mut out.diagnostics)
                    {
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
                                .map(|b| body_calls(b.syntax()).1)
                                .unwrap_or_default();
                            sig.fns.push(FnSig {
                                predictable: Predictable::No,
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
                                wait_at: if sig.is_block() {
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
                        if hs.predicted.is_none()
                            && !sig.is_editor()
                            && let Some(body) = h.body()
                        {
                            let (waits_itself, calls) = body_calls(body.syntax());
                            if waits_itself || !calls.is_empty() {
                                sig.fns.push(FnSig {
                                    predictable: Predictable::No,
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
                Member::Upgrade(u) if sig.is_block() => {
                    out.diagnostics.push(
                        Diagnostic::error(
                            "P0457",
                            u.keyword().map_or(u.range(), |k| k.range),
                            "a block keeps nothing of its own to upgrade: its state is its definition's properties",
                        )
                        .help("rename a property with `was` in the definition"),
                    );
                }
                Member::Upgrade(u) => {
                    let keyword_range = u.keyword().map_or(u.range(), |k| k.range);
                    if let Some(first) = &sig.upgrade {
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
                        reads: Vec::new(),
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
        // function is not named like an event its component handles.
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
                    .help("rename the function: the handler's code and the function would be one name to the engine"),
                );
            }
        }
        // A predicted handler runs on the presser's machine when its component is
        // there, and a component is there by what that machine has of it: a synced
        // var or a setting [P2]. With neither, the handler could never run there.
        if !sig.vars.iter().any(|v| v.audience != Audience::Server)
            && sig.settings.is_empty()
            && let Some(at) = sig.handlers.iter().find_map(|h| h.predicted)
        {
            out.diagnostics.push(
                Diagnostic::error(
                    "P0844",
                    at,
                    format!(
                        "`{}` has a predicted handler, but nothing the player's machine has: it would never run there",
                        sig.name
                    ),
                )
                .help("give the component a `sync` var or a setting: a plain `var` exists only on the server"),
            );
        }
        crate::blocks::check_catch_up(&sig, &mut out.diagnostics);
        if sig.is_block() {
            crate::blocks::check_block(&sig, &mut out.diagnostics);
            crate::blocks::check_states(&sig, cx.assets, &mut out.diagnostics);
        }
        if let Some(first) = out.components.iter().find(|c| c.name == sig.name) {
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
        out.components.push(sig);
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
        let holder = match cx.prelude.ty(&name.text) {
            Some(ty @ (Ty::Host(_) | Ty::Struct(_) | Ty::Entity | Ty::Player)) => {
                Holder::Extend(ty)
            }
            // No type: a dependency's component, which a glue mod extends, found for
            // the whole mod by [`glue_targets`] [X3; crossmod-1 G]. Every block that
            // names one component is one holder.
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
                            block: None,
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
                .help("a glue mod offers a trait for a dependency's component: `extend beltworks.Conveyor: Freezable { … }`"),
            );
        }
        match holders.iter_mut().find(|(_, h, _, _)| *h == holder) {
            Some((_, _, members, _)) => members.extend(e.members()),
            None => holders.push((name, holder, e.members().collect::<Vec<_>>(), None)),
        }
    }
    for (name, holder, members, glue) in holders {
        let mut sig = ComponentSig {
            name: name.text.clone(),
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
            client: None,
            offers: Vec::new(),
            unknown_offers: false,
            block: None,
            item: None,
            brains: Vec::new(),
            hooks: Vec::new(),
            brain_events: Vec::new(),
            public: false,
            foreign: None,
            internal_fns: Vec::new(),
            gizmo_for: None,
            glue_for: None,
            consts: Vec::new(),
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
                // Only a component's function pauses (the checker refuses a wait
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
        out.components.push(sig);
    }
    if let Some(free) = top_level(file, sf, cx, &mut out.diagnostics) {
        out.components.push(free);
    }
    // Error nodes at the item level were reported by the parser.
    let _ = SyntaxKind::Error;
    for c in &mut out.components {
        held_names(cx.prelude, file, c);
    }
    out
}

/// The components a component's signature names (what its `with`s ask, what its
/// settings point at), as the mod holds them: a dependency's this file imports
/// under another name is named by the mod's name for it [X1].
fn held_names(prelude: &HostPrelude, file: &str, c: &mut ComponentSig) {
    if prelude.imports.iter().all(|i| i.file != file) {
        return;
    }
    let held = |w: &mut String| *w = prelude.component_name(file, None, w);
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
fn top_level_clashes(components: &[ComponentSig]) -> Vec<(String, Diagnostic)> {
    let mut seen: Vec<(&str, &str)> = Vec::new();
    let mut out = Vec::new();
    for c in components.iter().filter(|c| c.is_free()) {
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

/// The functions and constants written at the top of file `file`, as one holder
/// [D4], or `None` when it has neither. A function takes no `self` and runs on no
/// entity; a constant is a value written out, as a setting's default is.
fn top_level(
    file: &str,
    sf: ast::SourceFile<'_>,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<ComponentSig> {
    let fns: Vec<ast::FnMember<'_>> = sf.top_fns().collect();
    let lets: Vec<ast::SettingMember<'_>> = sf.top_lets().collect();
    let first = fns
        .first()
        .and_then(|f| f.name())
        .or_else(|| lets.first().and_then(|l| l.name()))?;
    let mut sig = ComponentSig {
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
        client: None,
        offers: Vec::new(),
        unknown_offers: false,
        block: None,
        item: None,
        brains: Vec::new(),
        hooks: Vec::new(),
        brain_events: Vec::new(),
        public: false,
        foreign: None,
        internal_fns: Vec::new(),
        gizmo_for: None,
        glue_for: None,
        consts: Vec::new(),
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
                .help("leave out `pub` and `internal`; another mod reads a `pub` component's settings"),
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
                .help("a list, a slider or a placed thing is a component's setting: write the `let` inside it"),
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
                .help("leave out `pub`; another mod calls a `pub` component's functions"),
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
/// dependency's `pub` component it names, which its functions' `self` is (its `pub`
/// functions and vars, through the host, as a needed one's are), and the traits it
/// offers for that component's type. Or a dependency's `pub block`, whose blocks its
/// functions run on, `self` the block as a search finds it (its type and its
/// `.position`) [the owner's decision, 2026-12-05]. A name no dependency gives a
/// `pub` component or block is P0424, and the mod's own component or block type
/// offers its traits where it is declared.
pub fn glue_targets(
    prelude: &HostPrelude,
    components: &mut [ComponentSig],
) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    for gi in 0..components.len() {
        let Some(glue) = components[gi].glue_for.clone() else {
            continue;
        };
        let file = components[gi].file.clone();
        // A dependency's id may hold `-`, which a name writes `_`.
        let of_module = |c: &ComponentSig| {
            glue.module.as_ref().is_none_or(|m| {
                c.foreign
                    .as_ref()
                    .is_some_and(|f| f == m || f.replace('-', "_") == *m)
            })
        };
        let found = components.iter().position(|c| {
            c.is_component() && c.foreign.is_some() && c.local_name() == glue.name && of_module(c)
        });
        // Or a dependency's `pub block`: its functions run on one of the type's
        // blocks, `self`, found as a search finds it [X3; the owner's decision,
        // 2026-12-05].
        let block = components.iter().position(|c| {
            c.is_block() && c.foreign.is_some() && c.local_name() == glue.name && of_module(c)
        });
        let ty = match (found, block) {
            (Some(ci), _) => Ty::Remote(ci as u16),
            (None, Some(bi)) => {
                let key = components[bi].block.as_ref().and_then(|b| b.key.clone());
                let Some(key) = key else {
                    // A surface written before blocks' keys were.
                    let m = components[bi].foreign.clone().unwrap_or_default();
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
                if let Some(g) = &mut components[gi].glue_for {
                    g.block = Some(key);
                }
                Ty::FoundBlock
            }
            (None, None) => {
                let own = components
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
        let c = &mut components[gi];
        c.holder = Holder::Extend(ty);
        for f in &mut c.fns {
            if let Some(me) = f.params.first_mut().filter(|p| p.name == "self") {
                me.ty = ty;
            }
        }
        for (t, at) in &glue.traits {
            match prelude.trait_named(t) {
                Some(i) => c.offers.push((i, *at)),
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

/// Each function's parameter that takes one of the mod's components (`fn take(d:
/// Door)`): its type is that component on the entity a call passes, as `entity.Door`
/// and `self` are ([`Ty::Remote`]) [the owner's decision, 2026-12-05]. Only the
/// mod's own: a dependency's component is reached on the entity that carries it
/// (`e: Entity with Gauge`, then `e.Gauge`), and a name no component of the mod has
/// is P0201. A dependency's function, from its surface, takes its own mod's.
pub fn component_params(
    prelude: &HostPrelude,
    components: &mut [ComponentSig],
) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    for gi in 0..components.len() {
        let foreign = components[gi].foreign.clone();
        let file = components[gi].file.clone();
        for fi in 0..components[gi].fns.len() {
            for pi in 0..components[gi].fns[fi].params.len() {
                let Some((name, at)) = components[gi].fns[fi].params[pi].held.clone() else {
                    continue;
                };
                // As the mod holds it: a dependency's surface names its own mod's
                // components bare [X1].
                let held = match &foreign {
                    Some(m) => prelude.component_name("", Some(m), &name),
                    None => name.clone(),
                };
                let found = components
                    .iter()
                    .position(|c| c.is_component() && c.name == held && c.foreign == foreign);
                let ty = match found {
                    Some(ci) => Ty::Remote(ci as u16),
                    None => {
                        if foreign.is_none() {
                            out.push((
                                file.clone(),
                                no_component_param(prelude, components, &name, at),
                            ));
                        }
                        Ty::Error
                    }
                };
                let p = &mut components[gi].fns[fi].params[pi];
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

/// P0201 for a parameter's type `name` that is none of the mod's components: a
/// dependency's component, which a parameter doesn't take, or no component at all.
fn no_component_param(
    prelude: &HostPrelude,
    components: &[ComponentSig],
    name: &str,
    at: TextRange,
) -> Diagnostic {
    if let Some(c) = components
        .iter()
        .find(|c| c.is_component() && c.foreign.is_some() && c.name == name)
    {
        let m = c.foreign.as_deref().unwrap_or_default().replace('-', "_");
        let local = c.local_name().to_string();
        return Diagnostic::error(
            "P0201",
            at,
            format!("`{name}` is `{m}`'s component, and a parameter takes only this mod's own"),
        )
        .help(format!(
            "take the entity that carries it, `e: Entity with {name}`, and reach it there as `e.{local}`"
        ));
    }
    let mut d = Diagnostic::error("P0201", at, format!("there is no type `{name}`"));
    // The mod's own components, and its types a parameter may name.
    let known = components
        .iter()
        .filter(|c| c.is_component() && c.foreign.is_none())
        .map(|c| c.name.as_str())
        .chain(prelude.structs.iter().map(|s| s.name.as_str()));
    if let Some(close) = closest(name, known) {
        d = d.help(format!("did you mean `{close}`?"));
    }
    d
}

/// Whether `c` is a glue mod's holder for a dependency's component that was found:
/// what offers its traits for that component's type [X3; crossmod-1 G].
pub fn is_glue(c: &ComponentSig) -> bool {
    c.glue_for.is_some() && matches!(c.holder, Holder::Extend(Ty::Remote(_) | Ty::FoundBlock))
}

/// Whether `c` is a glue mod's holder for a dependency's block type: what offers
/// its traits for that type, run on one of its blocks [X3; the owner's decision,
/// 2026-12-05]. Its type's key is its [`Glue::block`].
pub fn is_glue_block(c: &ComponentSig) -> bool {
    is_glue(c) && c.holder == Holder::Extend(Ty::FoundBlock)
}

/// What only the whole mod can say of its declarations: each struct has what its
/// traits promise ([`check_traits`]), and no two declarations make one engine key
/// ([`key_collisions`]). `amounts` are the mod's amount types: name, where it is
/// declared, and its file. Each diagnostic comes with the path of its file.
pub fn check_mod(
    prelude: &HostPrelude,
    components: &[ComponentSig],
    amounts: &[(String, TextRange, String)],
) -> Vec<(String, Diagnostic)> {
    let mut out = check_traits(prelude, components);
    // A component's name is not a type's: `x.Name` would be two things. One of
    // the engine's types or plain enums may share it, as a mod's own type may
    // [X1]: in the mod's code the name is the component.
    for c in components.iter().filter(|c| c.runs()) {
        if prelude.ty(&c.name).is_some()
            && !(Ty::builtin(&c.name).is_none() && prelude.host_ty(&c.name) == prelude.ty(&c.name))
        {
            out.push((
                c.file.clone(),
                Diagnostic::error(
                    "P0404",
                    c.name_range,
                    format!(
                        "`{}` is already a type's name, so a component can't take it",
                        c.name
                    ),
                ),
            ));
        }
    }
    out.extend(top_level_clashes(components));
    out.extend(key_collisions(prelude, components, amounts));
    out.extend(carried_fields(prelude));
    out.extend(needs_and_events(prelude, components));
    // A type's functions have one name each, whichever block or file adds them: a
    // struct's own and those each `extend` of it adds. A brush's and a gizmo's are
    // their own, as a component's are: each brush has its `cell` [rung 16].
    let holders: Vec<&ComponentSig> = components
        .iter()
        .filter(|c| !c.runs() && c.holder.self_ty().is_some())
        .collect();
    for (i, later) in holders.iter().enumerate() {
        for f in &later.fns {
            let first = holders[..i].iter().find_map(|h| {
                (h.holder.self_ty() == later.holder.self_ty())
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
    out
}

/// The most bytes a motion's values may take: the engine's `MAX_MOTION_PARAMS`
/// (`manifold-player/src/motion.rs`), past which it refuses the motion's start
/// (`too-large`). A struct whose values could take more is P0851.
pub const MOTION_BYTES: u32 = 64;

/// A struct that offers one of the host's traits (a motion) is handed to the host
/// as its values, written out as bytes: each field must be one those bytes can
/// carry, or the host's side would read the fields after it from the wrong place.
/// An error at the field's type. A motion's values must also fit the engine's
/// limit at their largest, or its start could fail: an error at the struct.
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
                        "{what}, and a `{}` can't carry one: the engine keeps it as plain values",
                        tr.name
                    ),
                )
                .help(format!(
                    "a struct offering `{}` holds numbers, quantities, bools, enum cases, places, and structs or `?` of those; keep anything else in the component that starts it",
                    tr.name
                )),
            ));
        }
        let shape = s.shape();
        let size = s.ty.postcard_size();
        if tr.name == "Motion" && size > MOTION_BYTES {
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
                        "`{}`'s values can take up to {size} bytes, and the engine starts a motion of at most {MOTION_BYTES}",
                        s.name
                    ),
                )
                .help(format!(
                    "At their largest, in bytes: {}. A number takes up to 10, a place 24, a float or quantity 8. Split it into two motions, or keep the values the motion doesn't step with in the component that starts it.",
                    each.join(", ")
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
        Ty::Host(h) if h.repr == crate::ty::Repr::Point => None,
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

/// The engine names a component's parts, a motion kind and an amount kind by the
/// declaration's name in snake case ([`crate::predict::snake`]), so two names that
/// spell alike there (`CoinPurse` and `Coin_purse`) would share one key, and one
/// would be read with the other's codec. An error at the second of the two.
fn key_collisions(
    prelude: &HostPrelude,
    components: &[ComponentSig],
    amounts: &[(String, TextRange, String)],
) -> Vec<(String, Diagnostic)> {
    // What makes a key: what it is, and each one's name, place and file.
    let kinds: [(&str, Keyed<'_>); 3] = [
        (
            "component",
            // A dependency's is keyed in its own mod's namespace.
            components
                .iter()
                .filter(|c| c.is_component() && c.foreign.is_none())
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
            "amount",
            amounts
                .iter()
                .map(|(n, r, f)| (n.as_str(), *r, f.as_str()))
                .collect(),
        ),
    ];
    let mut out = Vec::new();
    for (what, mut named) in kinds {
        named.sort_by_key(|(_, r, f)| (*f, r.start));
        for (i, (name, range, file)) in named.iter().enumerate() {
            let key = crate::predict::snake(name);
            let Some((first, first_range, first_file)) = named[..i]
                .iter()
                .find(|(n, _, _)| n != name && crate::predict::snake(n) == key)
            else {
                continue;
            };
            let mut d = Diagnostic::error(
                "P0415",
                *range,
                format!(
                    "`{name}` and `{first}` are one {what} to the engine: both are `{key}` there"
                ),
            )
            .help(format!(
                "the engine names a {what} by its name in small letters with `_` between the words: rename one of them"
            ));
            if first_file == file {
                d = d.label(*first_range, format!("`{first}` is declared here"));
            } else {
                d = d.help(format!(
                    "the engine names a {what} by its name in small letters with `_` between the words: rename one of them (`{first}` is in {first_file})"
                ));
            }
            out.push((file.to_string(), d));
        }
    }
    out
}

/// What a component needs and hears exists: the component a `needs` names, and the
/// event of `on hinge.opened` among those `Hinge` declares. Said where each is
/// declared, used or not.
///
/// A `needs` may name a dependency's `pub` component (K2a), whose `pub` events a
/// handler hears (K2b). `P0607` is kept for the rule that belongs here: a handler of
/// another mod's `pub` event is an error at the event's name when that mod is not
/// under `[deps]` in mod.toml, since the engine delivers such an event only to mods
/// that list its raiser (and name its key). A dependency's component is known only
/// through its surface, so no such handler can be written yet. There is no central
/// list of codes: `P0606` (an asset of a mod that is no dependency) is the code
/// before it.
fn needs_and_events(
    prelude: &HostPrelude,
    components: &[ComponentSig],
) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    // Each component a type alias of the mod's names: one of the mod's or a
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
            if components
                .iter()
                .any(|x| x.is_component() && x.name == *name)
                || host_part(prelude, name)
                || public_trait(name)
            {
                continue;
            }
            let known = components
                .iter()
                .filter(|c| c.is_component())
                .map(|c| c.name.as_str());
            let mut d =
                Diagnostic::error("P0210", *range, format!("there is no component `{name}`"));
            if let Some(close) = closest(name, known) {
                d = d.help(format!("did you mean `{close}`?"));
            }
            out.push((a.file.clone(), d));
        }
    }
    // The mod's own: a dependency's is named only on another entity [X4].
    let real = |name: &str| {
        components
            .iter()
            .find(|c| c.is_component() && c.foreign.is_none() && c.name == name)
    };
    for c in components {
        // What a var keeps (`var hill: Zone?`) is a component, the mod's or a
        // dependency's [M1].
        for v in &c.vars {
            let Some((name, range)) = &v.held else {
                continue;
            };
            if components
                .iter()
                .any(|x| x.is_component() && x.name == *name)
            {
                if !matches!(v.ty, Ty::Opt(_)) {
                    out.push((
                        c.file.clone(),
                        Diagnostic::error(
                            "P0407",
                            *range,
                            format!("a component var keeps a `{name}` as `{name}?`: it is `none` until code sets it, and again once its entity is gone"),
                        )
                        .help(format!("write `var {}: {name}? = none`", v.name)),
                    ));
                }
                continue;
            }
            let known = components
                .iter()
                .filter(|c| c.is_component())
                .map(|c| c.name.as_str());
            let mut d = Diagnostic::error("P0201", *range, format!("there is no type `{name}`"));
            if let Some(close) = closest(name, known) {
                d = d.help(format!("did you mean `{close}`?"));
            }
            out.push((c.file.clone(), d));
        }
        // What a setting's thing must carry is a component of the mod; so is the
        // type of a setting that points at a placed thing, unless it is one of the
        // engine's (`Marker`).
        for s in &c.settings {
            let known = || {
                components
                    .iter()
                    .filter(|c| c.is_component())
                    .map(|c| c.name.as_str())
            };
            for (name, range) in &s.with {
                // `Prefab with Zone`: the mod's component or a dependency's [M1].
                if components
                    .iter()
                    .any(|x| x.is_component() && x.name == *name)
                {
                    continue;
                }
                let mut d =
                    Diagnostic::error("P0210", *range, format!("there is no component `{name}`"));
                if let Some(close) = closest(name, known()) {
                    d = d.help(format!("did you mean `{close}`?"));
                }
                out.push((c.file.clone(), d));
            }
            // A dependency's component too: a placed thing carrying it [K2d].
            if let Some((name, range)) = &s.named
                && real(name).is_none()
                && !components
                    .iter()
                    .any(|c| c.is_component() && c.foreign.is_some() && c.name == *name)
                && prelude.host_ty(name).is_none()
            {
                let mut d =
                    Diagnostic::error("P0201", *range, format!("there is no type `{name}`"));
                if let Some(close) = closest(name, known()) {
                    d = d.help(format!("did you mean `{close}`?"));
                }
                out.push((c.file.clone(), d));
            }
        }
        // What a parameter's `with` names is a component (the mod's or a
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
                if components
                    .iter()
                    .any(|x| x.is_component() && x.name == *name)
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
                let d = match components.iter().find(|x| x.name == *name) {
                    Some(x) => Diagnostic::error(
                        "P0210",
                        *range,
                        format!(
                            "`{name}` is {}, not a component",
                            match x.holder {
                                Holder::Struct(_) => "a struct",
                                Holder::Block => "a block type",
                                _ => "a type",
                            }
                        ),
                    )
                    .help("`with` names components: what an entity carries"),
                    None if prelude.component_clash(name).is_some() => {
                        let (a, b) = prelude.component_clash(name).unwrap_or_default();
                        clash_error(name, "component", a, b, *range)
                    }
                    None => {
                        let known = components
                            .iter()
                            .filter(|c| c.is_component())
                            .map(|c| c.name.as_str());
                        let d = Diagnostic::error(
                            "P0210",
                            *range,
                            format!("there is no component `{name}`"),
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
            if let Some(held) = real(&n.component)
                && c.is_block()
            {
                // Kept on the block's cell [B3; blocks-1b].
                out.extend(
                    crate::blocks::needed_by_block(c, n, held)
                        .into_iter()
                        .map(|d| (c.file.clone(), d)),
                );
                continue;
            }
            // The container its cell hosts [B3; the owner's decision, 2026-12-04]:
            // its definition names the layout.
            if c.is_block() && block_part(prelude, &n.component) {
                out.extend(
                    crate::blocks::container_need(c, n)
                        .into_iter()
                        .map(|d| (c.file.clone(), d)),
                );
                continue;
            }
            if c.is_block() && host_part(prelude, &n.component) {
                out.push((
                    c.file.clone(),
                    Diagnostic::error(
                        "P0456",
                        n.component_range,
                        format!(
                            "`{}` is the engine's, kept on an entity: a block needs a component of its own mod, kept on its cell",
                            n.component
                        ),
                    ),
                ));
                continue;
            }
            if real(&n.component).is_some() || host_part(prelude, &n.component) {
                continue;
            }
            // A dependency's `pub` component: the run needs it on its entity, calls
            // its `pub` functions there through the host and hears its `pub` events
            // [K2a, K2b; base-lib-1]. Client code and a block can't yet: their runs
            // reach only the mod's own parts.
            if let Some(module) = components
                .iter()
                .find(|x| x.name == n.component)
                .and_then(|x| x.foreign.as_deref())
            {
                if c.client.is_some() || c.is_block() {
                    out.push((
                        c.file.clone(),
                        Diagnostic::error(
                            "P0223",
                            n.component_range,
                            format!(
                                "`{}` is `{module}`'s: {} needs only its own mod's components",
                                n.component,
                                if c.is_block() {
                                    "a block"
                                } else {
                                    "client code"
                                }
                            ),
                        )
                        .help(format!(
                            "call it on the entity instead: `entity.{}.…` with `with {}`",
                            n.component, n.component
                        )),
                    ));
                }
                continue;
            }
            if let Some((a, b)) = prelude.component_clash(&n.component) {
                out.push((
                    c.file.clone(),
                    clash_error(&n.component, "component", a, b, n.component_range),
                ));
                continue;
            }
            let known = components
                .iter()
                .filter(|c| c.is_component())
                .map(|c| c.name.as_str());
            let mut d = Diagnostic::error(
                "P0210",
                n.component_range,
                format!("there is no component `{}`", n.component),
            );
            if let Some(close) = closest(&n.component, known) {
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
            if c.is_block() && *owner != c.name {
                out.push((
                    c.file.clone(),
                    Diagnostic::error(
                        "P0478",
                        h.event_range,
                        format!(
                            "a block hears only the events it raises on its own cells, not `{}`",
                            h.event
                        ),
                    )
                    .help(format!(
                        "hear it in a component, or raise an event of `{}`'s own on the cell",
                        c.name
                    )),
                ));
                continue;
            }
            // A placed thing that carries none of the mod's components, nor a
            // dependency's [K2d], has no events to hear.
            if let Some(i) = h.source
                && real(owner).is_none()
                && !components
                    .iter()
                    .any(|x| x.is_component() && x.foreign.is_some() && x.name == *owner)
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
            // An unknown component is the `needs` line's error. A dependency's
            // component lists only its `pub` events [K2b].
            let Some(of) = real(owner).or_else(|| {
                components
                    .iter()
                    .find(|x| x.is_component() && x.foreign.is_some() && x.name == *owner)
            }) else {
                continue;
            };
            if of.events.iter().any(|e| e.name == *event) {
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

/// The word a handler names the realm's events by: `on realm.happened`.
pub const REALM: &str = "realm";

/// `on realm.<event>`: the component of the mod that declares `<event>`, which a
/// realm component raises on the realm's carrier, where the handler's component
/// sits too [O8; rung 13]. One that no component declares, or that two do, is an
/// error at the handler.
pub fn realm_events(components: &mut [ComponentSig]) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    let declared: Vec<(String, String)> = components
        .iter()
        .filter(|c| c.is_component())
        .flat_map(|c| {
            c.events
                .iter()
                .map(move |e| (c.name.clone(), e.name.clone()))
        })
        .collect();
    for c in components.iter_mut() {
        let file = c.file.clone();
        for h in &mut c.handlers {
            let Some((of, ev)) = &h.script else { continue };
            if of != REALM {
                continue;
            }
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
                        format!("there is no event `realm.{ev}`"),
                    )
                    .help(format!(
                        "a realm's events are its components': declare `event {ev}(…)` in one of this mod's realm components"
                    )),
                )),
                many => out.push((
                    file.clone(),
                    Diagnostic::error(
                        "P0501",
                        h.event_range,
                        format!(
                            "`realm.{ev}` could be {}'s: name the realm's events once",
                            many.iter().map(|c| format!("`{c}`")).collect::<Vec<_>>().join(" or ")
                        ),
                    ),
                )),
            }
        }
    }
    out
}

/// Each struct and component of the mod offers its traits: every function a trait
/// promises, with exactly its types, unless the trait gives a default [X3].
pub fn check_traits(
    prelude: &HostPrelude,
    components: &[ComponentSig],
) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    // Who offers what: each struct (its functions take `self` first) and each
    // component that names a trait.
    struct Offerer<'a> {
        name: &'a str,
        file: &'a str,
        at: TextRange,
        holder: Option<&'a ComponentSig>,
        skip: usize,
        traits: Vec<u16>,
    }
    let mut offerers: Vec<Offerer<'_>> = Vec::new();
    for s in prelude.structs.iter().filter(|s| !s.file.is_empty()) {
        if prelude.is_foreign(&s.name) {
            continue;
        }
        offerers.push(Offerer {
            name: &s.name,
            file: &s.file,
            at: s.name_range,
            holder: components.iter().find(|c| c.holder == Holder::Struct(s.ty)),
            skip: 1,
            traits: s.traits.clone(),
        });
    }
    for c in components.iter().filter(|c| c.runs()) {
        offerers.push(Offerer {
            name: &c.name,
            file: &c.file,
            at: c.name_range,
            holder: Some(c),
            skip: 0,
            traits: c.offers.iter().map(|(t, _)| *t).collect(),
        });
    }
    // A glue mod's, for a dependency's component: its functions take `self` first
    // [crossmod-1 G].
    for c in components.iter().filter(|c| is_glue(c)) {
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
                match found {
                    None if tf.has_default => {}
                    None => out.push((
                        s.file.to_string(),
                        Diagnostic::error(
                            "P0425",
                            s.at,
                            format!("`{}` offers `{}`, so it needs `{}`", s.name, tname, tf.name),
                        )
                        .help(format!("add `{want} {{ … }}` to `{}`", s.name)),
                    )),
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
                        if params != wanted || f.fails != tf.fails || f.acts != tf.acts {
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
    // a struct's, a component's or a block type's, for a trait that says so [Q5;
    // trait-remainders]. (A trait's `acts` that the function leaves out is P0426
    // above.)
    for c in components {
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
                    "Remove `acts`. A struct's other functions only work things out."
                }
                _ => {
                    "Remove `acts`. A component's own functions may change it already; `acts` says a trait's function may."
                }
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

/// The functions a component leaves to its traits' defaults, added to it as its own
/// [X3]: the trait's code, compiled into each offerer that did not write the
/// function. A struct offering a trait too: a call through the trait on a data
/// value reaches its default as it reaches the struct's own [rung 13]. Run once
/// every file's items are known and before anything reads the components'
/// functions.
pub fn offered_defaults(prelude: &HostPrelude, components: &mut [ComponentSig]) {
    for c in components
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
                // A member of that name is the component's own answer (or its own
                // mistake, said where it is declared).
                if c.member_range(&tf.name).is_some() {
                    continue;
                }
                let qualified = format!("{}.{}", c.name, tf.name);
                // A struct's function is handed the struct first, as `self`; a glue
                // mod's, the dependency's component.
                let me = match c.holder {
                    Holder::Struct(ty) | Holder::Extend(ty) => Some(("self".to_string(), ty)),
                    _ => None,
                };
                c.fns.push(trait_fn_sig(tr, tf, at, qualified, me));
            }
        }
    }
}

/// Trait `tr`'s function `tf` as a function of an offerer that leaves it out (its
/// default) or of a holder that stands for every offerer: its own code is the trait's.
fn trait_fn_sig(
    tr: &crate::prelude::TraitSig,
    tf: &crate::prelude::TraitFn,
    at: TextRange,
    qualified: String,
    me: Option<(String, Ty)>,
) -> FnSig {
    FnSig {
        predictable: Predictable::No,
        name: tf.name.clone(),
        name_range: at,
        public: false,
        internal: false,
        params: me
            .into_iter()
            .chain(tf.params.iter().cloned())
            .map(|(n, ty)| HandlerParam {
                name: n,
                name_range: at,
                label: None,
                ty,
                filter: None,
                with: Vec::new(),
                with_at: at.end,
                with_ranges: Vec::new(),
                default: None,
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
        }),
        timer: None,
        getter: None,
        held: None,
        rest: false,
    }
}

/// A holder for each of the mod's own traits with a default that nothing of the mod
/// offers: its defaults copied in, as an offering component's are, so their code is
/// checked though nothing runs it yet [X3]. A holder of its own, checked beside the
/// mod's components and never built.
pub fn unoffered_trait_holders(
    prelude: &HostPrelude,
    components: &[ComponentSig],
) -> Vec<ComponentSig> {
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
        let offered = components
            .iter()
            .any(|c| c.offers.iter().any(|(o, _)| *o == t))
            || prelude.structs.iter().any(|s| s.traits.contains(&t));
        if offered {
            continue;
        }
        let mut sig = ComponentSig {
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
            holder: Holder::Component,
            client: None,
            offers: vec![(t, tr.name_range)],
            unknown_offers: false,
            block: None,
            item: None,
            brains: Vec::new(),
            hooks: Vec::new(),
            brain_events: Vec::new(),
            public: false,
            foreign: None,
            internal_fns: Vec::new(),
            gizmo_for: None,
            glue_for: None,
            consts: Vec::new(),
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
/// the middle of its own run. Run after [`mark_waits`].
pub fn trait_waits(
    prelude: &HostPrelude,
    components: &[ComponentSig],
) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    for c in components.iter().filter(|c| c.runs()) {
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
pub(crate) fn type_name(prelude: &HostPrelude, ty: Ty) -> String {
    struct N<'a>(&'a HostPrelude);
    impl crate::ty::Names for N<'_> {
        fn host_type_name(&self, id: u16) -> String {
            self.0.type_name(id)
        }
        fn enum_name(&self, id: u16) -> String {
            self.0.enum_name(id)
        }
        fn component_name(&self, _: u16) -> String {
            "?".into()
        }
        fn amount_name(&self, _: u16) -> String {
            "?".into()
        }
        fn trait_name(&self, id: u16) -> String {
            self.0.trait_name(id)
        }
        fn hidden(&self, ty: Ty) -> bool {
            self.0.hidden_payload(ty)
        }
    }
    ty.name(&N(prelude))
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_ascii_uppercase().to_string() + c.as_str(),
        None => String::new(),
    }
}

/// A type's name starts with a capital letter [C8]: a component, a struct, an enum,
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
        .help("types and components start with a capital letter; values, fields and functions with a small one")
        .fix(format!("rename it `{fixed}`"), name.range, fixed),
    );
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

/// Client code hears `on frame` and the `sync` events of what it needs, and nothing
/// else [P6; rung 14; dec: `sync` events].
/// A Local action named outside client code (P0514): the server never hears it
/// [P1, D5; client-team].
pub fn local_action(range: TextRange, action: &str, what: &str) -> Diagnostic {
    Diagnostic::error(
        "P0514",
        range,
        format!("`@{action}` is a Local action: only client code hears it, so `{what}` can't"),
    )
    .help("handle it in a `client component` (`on press(@…)`, `me.input.held(@…)`), or declare the action `scope: Simulation` for the server to hear it")
}

fn client_hears(range: TextRange, event: &str) -> Diagnostic {
    Diagnostic::error(
        "P0853",
        range,
        format!(
            "client code hears `on frame` and the `sync` events of what it needs, not `on {event}`"
        ),
    )
    .help("draw each frame in `on frame(dt: time)`; the server's code hears the rest")
}

/// A var's signature. `client`: the component is a `client component`, whose vars
/// are each machine's own (a cue may be kept in one) [P6; tags-and-cues].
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

fn var_sig(
    v: ast::VarMember<'_>,
    cx: &ItemCx<'_>,
    client: bool,
    diags: &mut Vec<Diagnostic>,
) -> Option<VarSig> {
    if broken(v.syntax()) {
        return var_sig_in(v, cx, client, &mut Vec::new());
    }
    var_sig_in(v, cx, client, diags)
}

fn var_sig_in(
    v: ast::VarMember<'_>,
    cx: &ItemCx<'_>,
    client: bool,
    diags: &mut Vec<Diagnostic>,
) -> Option<VarSig> {
    let name = v.name()?;
    lower_name_check(name, diags);
    mod_name_check(cx.prelude, name, diags);
    let audience = match v.sync() {
        None => Audience::Server,
        Some(s) => match s.audience.as_deref() {
            None => Audience::Public,
            Some("owner") => Audience::Owner,
            // Players with a screen open on it [C4].
            Some("viewers") => Audience::Viewers,
            // Players who share a team of that kind: a team kind's component, as
            // `player.team(Party)` names it [M6].
            Some(kind) if cx.prelude.component_keys.contains_key(kind) => {
                let key = &cx.prelude.component_keys[kind];
                if !cx.assets.has(key, "team_kind") {
                    let file = key.split_once(':').map_or(key.as_str(), |(_, n)| n);
                    diags.push(
                        Diagnostic::error(
                            "P0406",
                            s.range,
                            format!(
                                "`sync({kind})` shows a value to players who share a team of a kind, and `{kind}` is a team's kind only where the data declares the team kind `{key}`"
                            ),
                        )
                        .help(format!(
                            "declare `data/team_kinds/{file}.ron` with `id: \"{key}\"`, or use `sync`, `sync(owner)` or `sync(viewers)`"
                        )),
                    );
                }
                Audience::team(key)
            }
            Some(other) => {
                diags.push(
                    Diagnostic::error(
                        "P0406",
                        s.range,
                        format!("`sync({other})` names no audience: no team kind is called `{other}`"),
                    )
                    .help("use `sync` (everyone who can see it), `sync(owner)`, `sync(viewers)` (players with a screen open on it) or `sync(Party)`, a team kind"),
                );
                Audience::Public
            }
        },
    };
    // `var hill: Zone? = none`: a name no type has may be a component, the mod's or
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
        .and_then(|t| held_component(cx, t));
    let declared = v.ty().and_then(|t| {
        // A list has no name of its own: the whole of it is where it is written.
        let at = t.name().map_or(t.range(), |n| n.range);
        if held.is_some() {
            let kept = if t.optional() {
                Ty::opt(Ty::Entity)
            } else {
                Ty::Entity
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
                        "`{}` nests {} deep, and the engine keeps at most 8: lists, maps (two each), structs and optionals count",
                        name.text,
                        composite_depth(ty)
                    ),
                ));
                None
            }
            Some(ty) if var_type_ok(ty) => Some((ty, at)),
            // A cue is this machine's own: a client component's var keeps one, and no
            // other [P6; tags-and-cues].
            Some(ty) if holds_handle(ty) => {
                // A world is the server's to name, and any component may keep one
                // [O8; experience-worlds].
                if client || !machine_local(cx.prelude, ty) {
                    return Some((ty, at));
                }
                // An item's id lasts the session, and a server component's vars
                // save: a reload may give the item another id [O6].
                if is_item_id(cx.prelude, ty) {
                    diags.push(
                        Diagnostic::error(
                            "P0407",
                            at,
                            format!(
                                "a component var can't be {}: an item's id lasts the session, and a reload may change it",
                                a_type(cx.prelude, ty)
                            ),
                        )
                        .help("pass it on as you run (`holder.Tracker.saw(item: item.id)`), or keep it in a `client component`'s var, which doesn't save"),
                    );
                    return None;
                }
                diags.push(
                    Diagnostic::error(
                        "P0407",
                        at,
                        format!(
                            "a component var can't be {}: a cue is the machine's that played it",
                            a_type(cx.prelude, ty)
                        ),
                    )
                    .help("keep it in a `client component`'s var, where client code plays and stops it"),
                );
                None
            }
            // A map keyed by an item's id: the ids last the session, so a server
            // component's var can't keep one; a client component's, which doesn't
            // save, may [O6; item-id].
            Some(ty) if matches!(ty, Ty::Map(kv) if is_item_id(cx.prelude, kv.0)) => {
                if client {
                    return Some((ty, at));
                }
                diags.push(
                    Diagnostic::error(
                        "P0407",
                        at,
                        "a component var can't keep a map by item ids: an item's id lasts the session, and a reload may change it",
                    )
                    .help("pass the id on as you run (`holder.Tracker.saw(item: item.id)`)"),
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
                diags.push(Diagnostic::error(
                    "P0407",
                    at,
                    format!("a component var can't be {what} in this compiler yet"),
                ));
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
    if let Some((Ty::Amount(a), _)) = declared {
        let zero = v.init().is_none_or(|e| match e.kind() {
            ExprKind::Field {
                base: Some(base),
                name: Some(n),
            } => {
                matches!(base.kind(), ExprKind::Name(t) if cx.amounts.get(a as usize) == Some(&t.text))
                    && n.text == "zero"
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
                        name.text, cx.amounts[a as usize]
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
            ty: Ty::Amount(a),
            audience,
            init: Const::Int(0),
            was: v.was().iter().map(|t| t.text.clone()).collect(),
            public: v.is_pub(),
            held: None,
        });
    }
    let init = v
        .init()
        .and_then(|e| var_init(e, &name.text, declared.map(|d| d.0), cx, diags));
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
                diags.push(
                    Diagnostic::error(
                        "P0412",
                        range,
                        format!(
                            "`{}` starts as `none`, so say what it holds otherwise",
                            name.text
                        ),
                    )
                    .help("give it a type: `var rounds: Task? = none`"),
                );
                return None;
            }
            if !var_type_ok(vty) {
                diags.push(Diagnostic::error(
                    "P0407",
                    range,
                    format!("a component var can't be {} in this compiler yet", vty.a()),
                ));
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
    })
}

/// The component a var's written type names (`Zone?`): a single capitalised name
/// that is no type, no amount and no list, map or range, or a dependency's
/// component named by its mod (`belta.Gauge?`), and its place [M1, X1].
fn held_component(cx: &ItemCx<'_>, t: ast::TypeRef<'_>) -> Option<(String, TextRange)> {
    if t.is_map() || t.is_list() || t.range_type().is_some() {
        return None;
    }
    let n = t.name()?;
    // `belta.Gauge?`: a dependency's component named by its mod, as the mod holds it
    // [X1; the owner's decision, 2026-12-05].
    if let Some(q) = t.qualifier() {
        let prelude = cx.prelude;
        let [id] = prelude.mods_written(&q.text)[..] else {
            return None;
        };
        let theirs = prelude
            .dep_components
            .iter()
            .any(|(m, c, _)| m == id && *c == n.text);
        return theirs.then(|| (prelude.component_name("", Some(id), &n.text), n.range));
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

/// The types a component var may have in this compiler.
/// A `Cue` or a `Cue?`: what client code keeps of a cue it played [tags-and-cues].
fn holds_handle(ty: Ty) -> bool {
    matches!(ty.inner().unwrap_or(ty), Ty::Host(h) if h.repr == crate::ty::Repr::Handle)
}

/// Whether a handle is an item's id (`ItemId`), which lasts the session [O6].
fn is_item_id(prelude: &HostPrelude, ty: Ty) -> bool {
    matches!(ty.inner().unwrap_or(ty), Ty::Host(h) if prelude.type_name(h.id) == "ItemId")
}

/// Whether a handle names something of one machine's (a cue it played), which only
/// that machine's client code keeps, or lasts only the session (an item's id), which
/// only a client component's var keeps, since those don't save; any other handle (a
/// `WorldSpace`, the server's) a component var may keep [P6; O8, experience-worlds;
/// O6].
fn machine_local(prelude: &HostPrelude, ty: Ty) -> bool {
    match ty.inner().unwrap_or(ty) {
        Ty::Host(h) => prelude.type_name(h.id) != "WorldSpace",
        _ => true,
    }
}

fn var_type_ok(ty: Ty) -> bool {
    match ty {
        Ty::Int
        | Ty::Bool
        | Ty::Str
        | Ty::Text
        | Ty::Amount(_)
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
        | Ty::TimeOfDay
        | Ty::Task => true,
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
            // again each time the component's state is read [T6].
            Ty::Entity => true,
            // A block's place too, three whole numbers [B6].
            Ty::Host(h) => matches!(
                h.repr,
                crate::ty::Repr::Point | crate::ty::Repr::Placed | crate::ty::Repr::BlockPos
            ),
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
            Ty::Struct(s) => !s.unique && s.fields.iter().all(|(_, f)| record_field_ok(*f)),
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
            | Ty::TimeOfDay
            | Ty::Str
            | Ty::Text
            | Ty::Player => true,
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
    record_field_ok(ty) || matches!(ty, Ty::Host(h) if h.repr == crate::ty::Repr::BlockPos)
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
        Ty::Player | Ty::Amount(_) | Ty::Str => true,
        Ty::Host(h) if h.repr == crate::ty::Repr::Stack => true,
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
    matches!(
        ty,
        Ty::Int | Ty::Str | Ty::Player | Ty::Entity | Ty::Enum(_)
    ) || matches!(ty, Ty::Host(h) if matches!(h.repr, crate::ty::Repr::Placed | crate::ty::Repr::Handle))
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
        Ty::Str | Ty::Text | Ty::Player | Ty::Entity | Ty::Thing(_) => true,
        Ty::List(t) => list_item_ok(*t),
        // A map of what a kept list may hold [A5; lang-core-2].
        Ty::Map(kv) => saved_map_key_ok(kv.0) && !kv.1.is_unique() && list_item_ok(kv.1),
        Ty::Struct(s) => s.fields.iter().all(|(_, f)| match f {
            Ty::Str | Ty::Text | Ty::Player => true,
            Ty::List(t) => list_item_ok(**t),
            Ty::Map(_) => list_item_ok(*f),
            other => record_field_ok(*other),
        }),
        Ty::Opt(t) => !matches!(*t, Ty::Opt(_)) && list_item_ok(*t),
        other => record_field_ok(other),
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
        Ty::Player | Ty::Enum(_) => 1,
        Ty::Host(h)
            if matches!(
                h.repr,
                crate::ty::Repr::Point | crate::ty::Repr::Stack | crate::ty::Repr::BlockPos
            ) =>
        {
            1
        }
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
        | Ty::Moment
        | Ty::TimeOfDay => true,
        Ty::Host(h) => h.repr == crate::ty::Repr::Point,
        Ty::Struct(s) => s.fields.iter().all(|(_, f)| record_field_ok(*f)),
        // A thing a kept record holds may be missing: it reads `none` once its entity
        // is gone [lang-core-4, PROVISIONAL].
        Ty::Opt(t) => matches!(*t, Ty::Thing(_)),
        _ => false,
    }
}

/// A var's starting value, written out (see [`written`]). With no type written, a
/// bare `.case` can't say which enum the var is [M5].
fn var_init(
    e: ast::Expr<'_>,
    var: &str,
    want: Option<Ty>,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<(Const, Ty, TextRange)> {
    // A list kept in a var starts as a list written out of values [T3; lang-core-2].
    if let ExprKind::List(items) = e.kind() {
        let mut item = want.and_then(Ty::item);
        let mut out = Vec::new();
        for x in items {
            match written(x, item, cx.prelude, diags) {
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
                            "a list's starting items are values written out in this compiler",
                        )
                        .help("numbers, strings, bools or enum cases; add the rest in code"),
                    );
                    return None;
                }
            }
        }
        let Some(item) = item else {
            diags.push(
                Diagnostic::error(
                    "P0412",
                    e.range(),
                    format!("`{var}` starts empty, so say what it holds"),
                )
                .help("give it a type: `var queue: [Player] = []`"),
            );
            return None;
        };
        return Some((Const::List(out), Ty::list(item), e.range()));
    }
    match written(e, want, cx.prelude, diags) {
        Written::Value(c, ty, range) => Some((c, ty, range)),
        Written::Reported => None,
        Written::BareCase(case, case_range) => {
            // The enum that has the case is the one meant: the help names it.
            let owner = cx.prelude.enums.iter().find(|en| en.cases.contains(&case));
            let mut d = Diagnostic::error(
                "P0209",
                case_range,
                format!("`.{case}` doesn't say which enum it comes from."),
            );
            if let Some(en) = owner {
                let full = format!("{}.{}", en.name, case);
                let at = en.cases.iter().position(|c| *c == case).unwrap_or(0);
                let other = en
                    .cases
                    .get(at + 1)
                    .or_else(|| en.cases.first())
                    .cloned()
                    .unwrap_or_default();
                d = d
                    .help(format!(
                        "`{var}` gets its type from its starting value, so the starting value has to name it: `{full}`. After that, `.{other}` works anywhere `{var}` is used."
                    ))
                    .fix(format!("Write {full}"), e.range(), full.clone());
            } else {
                d = d.help("write the enum's name before it: `Phase.waiting`");
            }
            diags.push(d);
            None
        }
        Written::Not => {
            diags.push(
                Diagnostic::error(
                    "P0409",
                    e.range(),
                    "a starting value must be a literal in this compiler",
                )
                .help("write the value itself, such as `0`, `true` or `\"\"`"),
            );
            None
        }
    }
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
        ExprKind::Paren(Some(inner)) => written(inner, want, prelude, diags),
        ExprKind::Literal(t) if t.kind == SyntaxKind::Asset => Written::Not,
        ExprKind::Literal(t) if !fixed_text(t, diags) => Written::Reported,
        // Text with `{…}` written here: nothing fills them in (P0479).
        ExprKind::Text(lit) => {
            fixed_text(&lit.token(), diags);
            Written::Reported
        }
        ExprKind::Literal(t) => {
            let before = diags.len();
            match literal(t, diags) {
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
            match written(inner, want, prelude, diags) {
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
            let (en, found) = match enum_named(base, prelude, diags) {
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
        } => written_case(callee, &args, e.range(), want, prelude, diags),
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
/// written is when it names none.
fn enum_named<'a>(
    base: ast::Expr<'a>,
    prelude: &HostPrelude,
    diags: &mut Vec<Diagnostic>,
) -> Result<(&'a SyntaxToken, Option<Ty>), Written> {
    match base.kind() {
        ExprKind::Name(en) => Ok((en, prelude.ty(&en.text))),
        ExprKind::Field {
            base: Some(q),
            name: Some(en),
        } => {
            let ExprKind::Name(q) = q.kind() else {
                return Err(Written::Not);
            };
            if q.text == crate::prelude::ENGINE && prelude.mods_written(&q.text).is_empty() {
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
        } => match enum_named(base, prelude, diags) {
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
        match case_value_written(v, *fty, field, prelude, diags) {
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
    diags: &mut Vec<Diagnostic>,
) -> Option<Const> {
    if matches!(want, Ty::Host(h) if h.repr == crate::ty::Repr::Point)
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
    match written(v, Some(want), prelude, diags) {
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
            diags.push(
                Diagnostic::error(
                    "P0209",
                    range,
                    format!("`.{case}` doesn't say which enum it comes from."),
                )
                .help("write the enum's name before it: `Phase.waiting`"),
            );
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
pub(crate) fn a_type(prelude: &HostPrelude, ty: Ty) -> String {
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
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<Ty> {
    let ty = cx.type_ref(t, diags)?;
    let Ty::List(item) = ty else { return Some(ty) };
    if list_item_written(*item) {
        return Some(ty);
    }
    let what = a_type(cx.prelude, *item);
    diags.push(
        Diagnostic::error(
            "P0418",
            t.range(),
            format!("a list setting holds values written out: assets, numbers or enum cases, and this holds {what}"),
        )
        .help("a list of placed things or entities isn't built in this compiler yet: use a setting for each"),
    );
    None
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
        let want_item = *item_ty.get_or_insert(ty);
        match fit(c, ty, want_item) {
            Some((c, _)) => out.push(c),
            None => {
                diags.push(Diagnostic::error(
                    "P0301",
                    item.range(),
                    format!(
                        "this list holds {}, and this is {}",
                        a_type(cx.prelude, want_item),
                        a_type(cx.prelude, ty)
                    ),
                ));
                ok = false;
            }
        }
    }
    let item_ty = item_ty?;
    if !list_item_written(item_ty) {
        diags.push(Diagnostic::error(
            "P0418",
            e.range(),
            format!(
                "a list setting holds values written out: assets, numbers or enum cases, and this holds {}",
                a_type(cx.prelude, item_ty)
            ),
        ));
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
            return list_setting_type(t, cx, diags);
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
            // A name that is no type may be one of the mod's components: a placed
            // thing that carries it (`let lever: Button`) [M1]. Whether there is
            // such a component is checked with the whole mod in view. One that may
            // be `none` is refused as a host's placed thing is (`let hill: Zone?`,
            // base-logic's `Zone` since ladder-on-base 2).
            None if s.init().is_none() && cx.prelude.host_ty("Marker").is_some() => {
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
                cx.prelude.host_ty("Marker")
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
    let with: Vec<(String, TextRange)> = s.ty().map(|t| cx.prelude.with_of(t)).unwrap_or_default();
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
            placed: !matches!(ty, Ty::Host(h)
                if cx.prelude.types.get(h.id as usize).is_some_and(|t| t.name == "Team")),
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
        Some(d @ Ty::Host(h)) if h.repr == crate::ty::Repr::Point => Some(d),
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
        match written(e, None, cx.prelude, diags) {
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
            .help("a setting stays inside its range: the inspector's slider goes from one end to the other"),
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
            let model_member = cx.prelude.member(Ty::Entity, &model_name.text);
            let part_member = model_member.and_then(|m| cx.prelude.member(m.result, &part.text));
            let arg = args.first().and_then(|a| a.value());
            match (is_entity, part_member, arg.map(|a| a.kind())) {
                // A part named by text with `{…}`: nothing fills them in (P0479).
                (true, Some(pm), Some(ExprKind::Text(lit)))
                    if pm.target.as_deref() == Some("guest:part") && args.len() == 1 =>
                {
                    fixed_text(&lit.token(), diags);
                    None
                }
                (true, Some(pm), Some(ExprKind::Literal(t)))
                    if t.kind == SyntaxKind::Str
                        && pm.target.as_deref() == Some("guest:part")
                        && args.len() == 1 =>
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
        // A team's component where a `TeamKind` is wanted: its kind, keyed like
        // the component (`Party` is `game:party`) [M6; rung 13].
        ExprKind::Name(t)
            if want.and_then(|w| team_kind(cx.prelude, w)).is_some()
                && cx.prelude.component_keys.contains_key(&t.text) =>
        {
            let ty = want.and_then(|w| team_kind(cx.prelude, w))?;
            let key = cx.prelude.component_keys[&t.text].clone();
            if !cx.assets.has(&key, "team_kind") {
                diags.push(no_team_kind(t, &key));
                return None;
            }
            Some((Const::Asset(key), ty, false))
        }
        _ => match written(e, want, cx.prelude, diags) {
            Written::Value(c, ty, _) => {
                let zero = c == Const::Int(0) || c == Const::float(0.0);
                Some((c, ty, matches!(ty, Ty::Int | Ty::Float) && !zero))
            }
            Written::Reported => None,
            Written::BareCase(case, range) => {
                diags.push(
                    Diagnostic::error(
                        "P0209",
                        range,
                        format!("`.{case}` doesn't say which enum it comes from."),
                    )
                    .help("write the enum's name before it: `Phase.waiting`"),
                );
                None
            }
            Written::Not => not_constant(e, diags),
        },
    }
}

/// The `TeamKind` type `ty` is, or holds as an optional: what a team's
/// component names where it is wanted [M6; rung 13].
pub(crate) fn team_kind(prelude: &HostPrelude, ty: Ty) -> Option<Ty> {
    let inner = match ty {
        Ty::Opt(t) => *t,
        t => t,
    };
    match inner {
        Ty::Host(h)
            if prelude
                .types
                .get(h.id as usize)
                .and_then(|t| t.asset_kind.as_deref())
                == Some("team_kind") =>
        {
            Some(inner)
        }
        _ => None,
    }
}

/// A component named as a team's kind whose entry the mod's data doesn't declare.
pub(crate) fn no_team_kind(name: &SyntaxToken, key: &str) -> Diagnostic {
    let file = key.split_once(':').map_or(key, |(_, n)| n);
    Diagnostic::error(
        "P0219",
        name.range,
        format!(
            "`{}` is a team's kind only where the data declares the team kind `{key}`",
            name.text
        ),
    )
    .help(format!(
        "a team's kind is its component, keyed like it: declare `data/team_kinds/{file}.ron` with `id: \"{key}\"`"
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
        .filter(|ty| matches!(ty, Ty::Host(h) if h.repr == crate::ty::Repr::Point))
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
        if cx.prelude.host_ty(&t.text).is_some_and(|ty| matches!(ty, Ty::Host(h) if h.repr == crate::ty::Repr::Point)));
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
    match written(v, Some(want), cx.prelude, diags) {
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
            diags.push(
                Diagnostic::error(
                    "P0209",
                    range,
                    format!("`.{case}` doesn't say which enum it comes from."),
                )
                .help("write the enum's name before it: `Phase.waiting`"),
            );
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

/// Whether a quantity is counted in ticks (`20t`, `2/t`): how long a tick lasts is the
/// world's, so no constant holds one.
fn in_ticks(text: &str) -> bool {
    let unit = text.trim_start_matches(|c: char| c.is_ascii_digit() || c == '_' || c == '.');
    unit == "t" || unit.ends_with("/t")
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

pub fn literal(t: &SyntaxToken, diags: &mut Vec<Diagnostic>) -> Option<(Const, Ty)> {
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
            None if in_ticks(&t.text) => {
                diags.push(
                    Diagnostic::error(
                        "P0902",
                        t.range,
                        format!(
                            "`{}` is counted in ticks, and how long a tick lasts is the world's: outside a block's timer (`on every 20t`), this compiler takes times in `ms`, `s`, `min`, `h` and `d`",
                            t.text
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
                    format!(
                        "`{}`: this unit isn't supported by this compiler yet",
                        t.text
                    ),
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
            Some((Const::Int(h * 3600 + m * 60), Ty::TimeOfDay))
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
    written_type_in(cx.prelude, cx.file, cx.amounts, t?, diags)
}

/// What a type written in a mod's own code is: a built-in, one of the prelude's,
/// the mod's or a dependency's (by its bare name, or its mod's first [X1]), an
/// amount of the mod, a list of one of those, each maybe missing (`T?`). A trait's
/// name is a thing that offers it [X3]. `Ty::Error` for one that names nothing
/// (reported here); `None` for one the parser could not read.
pub fn written_type(
    prelude: &HostPrelude,
    amounts: &[String],
    t: ast::TypeRef<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<Ty> {
    written_type_in(prelude, "", amounts, t, diags)
}

/// [`written_type`], in file `file`, whose `import`s rename types [X1].
pub fn written_type_in(
    prelude: &HostPrelude,
    file: &str,
    amounts: &[String],
    t: ast::TypeRef<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<Ty> {
    let written_type =
        |prelude: &HostPrelude,
         amounts: &[String],
         t: ast::TypeRef<'_>,
         diags: &mut Vec<Diagnostic>| { written_type_in(prelude, file, amounts, t, diags) };
    let optional = |ty: Ty| if t.optional() { Ty::opt(ty) } else { ty };
    // `[int: Listing]` [A5]. Its keys are ints, strings or players [rung 13].
    if t.is_map() {
        let key_ref = t.item()?;
        let key = written_type(prelude, amounts, key_ref, diags)?;
        let value = written_type(prelude, amounts, t.map_value()?, diags)?;
        if key.is_error() || value.is_error() {
            return Some(Ty::Error);
        }
        if !map_key_ok(key) {
            diags.push(Diagnostic::error(
                "P0920",
                key_ref.range(),
                format!(
                    "a map's keys are ints, strings, players, entities, enum cases, teams or item ids in this compiler, and this is {}",
                    a_type(prelude, key)
                ),
            ));
            return Some(Ty::Error);
        }
        // A one-of-a-kind value is kept in a cell named by its int key
        // (`listings/7`) [A5, A6].
        if key != Ty::Int && value.is_unique() {
            diags.push(
                Diagnostic::error(
                    "P0920",
                    key_ref.range(),
                    "a map that holds items or coins has int keys in this compiler",
                )
                .help("key it by an int, and keep the text in the value"),
            );
            return Some(Ty::Error);
        }
        return Some(optional(Ty::map(key, value)));
    }
    if t.is_list() {
        let item = written_type(prelude, amounts, t.item()?, diags)?;
        return Some(optional(Ty::list(item)));
    }
    if !mod_known(prelude, t, diags) {
        return Some(Ty::Error);
    }
    // `0..100 step 5` is what a setting may hold: a slider's ends [E6]. Anywhere
    // else a value of it is a number.
    if let Some(r) = t.range_type() {
        diags.push(
            Diagnostic::error(
                "P0933",
                r.range(),
                "a range is a setting's type: it gives the inspector a slider",
            )
            .help("here, write the type its values have: `int`, `float`, `distance` or `angle`"),
        );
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
            amounts
                .iter()
                .position(|a| *a == named)
                .map(|i| Ty::Amount(i as u16))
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
/// component or type of it (`import beltworks.Conveyor`), which the file then calls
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
        let component = prelude
            .dep_components
            .iter()
            .any(|(dm, dn, _)| *dm == id && *dn == n.text);
        let held = prelude.type_of_mod(&id, &n.text);
        let ty = prelude.ty(held).is_some() && prelude.mod_of(held) == id;
        if !component && !ty {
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

/// P0609: a component's name two dependencies share, written bare: which is
/// meant? Qualifying it says, and so does an `import` [X1].
pub fn clash_error(name: &str, kind: &str, a: &str, b: &str, at: TextRange) -> Diagnostic {
    Diagnostic::error(
        "P0609",
        at,
        format!("`{name}` is a {kind} of both `{a}` and `{b}`, so this can't say which."),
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
                format!("the engine has no type `{}`", n.text),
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
    sig: &ComponentSig,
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
    sig: &ComponentSig,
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
        // `d: Door`: one of the mod's components, which the whole mod's
        // [`component_params`] finds; kept as an entity until then [the owner's
        // decision, 2026-12-05].
        let held = p.ty().and_then(|t| held_component(cx, t));
        let written = match &held {
            Some(_) => p.ty().map(|t| {
                if t.optional() {
                    Ty::opt(Ty::Entity)
                } else {
                    Ty::Entity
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
                    .help("a function's parameters say what they take: `opening: bool`"),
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
                        .with_of(t.item().unwrap_or(t))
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
                        .with_of(t.item().unwrap_or(t))
                        .into_iter()
                        .map(|(_, r)| r)
                        .collect()
                })
                .unwrap_or_default(),
            // What a call that leaves the parameter out passes: a value written out
            // (`in_group: string = ""`), filled in at the call, in this mod and in a
            // dependent alike (its surface writes the default) [base-lib-3; was
            // P0911].
            default: p.default().and_then(|d| param_default(d, ty, cx, diags)),
            held,
        });
    }
    let ret = f
        .ret()
        .map_or(Some(Ty::Unit), |t| cx.type_ref(t, diags))
        .unwrap_or(Ty::Error);
    let (waits_itself, calls) = code.map(body_calls).unwrap_or_default();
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
    // The amount its body mints: `Coins.mint(`.
    let mints = code.and_then(|b| {
        let toks: Vec<&SyntaxToken> = b
            .descendant_tokens()
            .into_iter()
            .filter(|t| !t.kind.is_trivia() && t.kind != SyntaxKind::Newline)
            .collect();
        toks.windows(3).find_map(|w| {
            (cx.amounts.contains(&w[0].text) && w[1].text == "." && w[2].text == "mint")
                .then(|| w[0].text.clone())
        })
    });
    Some(FnSig {
        predictable: Predictable::No,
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

/// Whether `name` is something of the host's that an entity has and a component may
/// need: a host type carried as its entity (`PathFollower`), which entities reach
/// by its name (`foe.PathFollower`).
pub fn host_part(prelude: &HostPrelude, name: &str) -> bool {
    matches!(prelude.host_ty(name), Some(Ty::Host(h)) if h.repr == crate::ty::Repr::Entity)
        && prelude.member(Ty::Entity, name).is_some()
}

/// Whether `name` is something of the host's that a block has on its own cell and
/// may need: a host type carried as an entity that `ThisBlock` has a member of by
/// its name (`Inventory`, the container the cell hosts) [B3].
pub fn block_part(prelude: &HostPrelude, name: &str) -> bool {
    matches!(prelude.host_ty(name), Some(Ty::Host(h)) if h.repr == crate::ty::Repr::Entity)
        && prelude
            .host_ty("ThisBlock")
            .is_some_and(|block| prelude.member(block, name).is_some())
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

fn handler_sig(
    sig: &ComponentSig,
    members: &[(String, TextRange)],
    h: ast::Handler<'_>,
    member_index: usize,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<HandlerSig> {
    let component = &sig.name;
    let prelude = cx.prelude;
    // Editor code hears its own event, and only that; no other code hears either
    // [E2, E5].
    let own = crate::editor::own_event(sig.holder);
    let heard: Vec<&str> = h.event().iter().map(|t| t.text.as_str()).collect();
    let heard = heard.join(".");
    if let Some(own) = own
        && (h.request().is_some() || heard != own)
    {
        let what = if sig.is_brush() { "a brush" } else { "a gizmo" };
        let mut d = Diagnostic::error(
            "P0941",
            h.event_range(),
            format!("{what} hears only `on {own}`"),
        );
        d = if sig.is_brush() {
            d.help("`on stroke(area: BrushArea)` runs while you hover, for the preview, and once more when you let go")
        } else {
            d.help("`on draw(selected: bool)` runs each editor frame for every entity with the component")
        };
        diags.push(d);
        return None;
    }
    let editors = [Holder::Brush, Holder::Gizmo].map(crate::editor::own_event);
    if own.is_none() && editors.contains(&Some(heard.as_str())) && h.request().is_none() {
        diags.push(
            Diagnostic::error(
                "P0942",
                h.event_range(),
                if heard == "stroke" {
                    "`stroke` is a brush's: a component's code runs in the game"
                } else {
                    "`draw` is a gizmo's: a component's code runs in the game"
                },
            )
            .help(if heard == "stroke" {
                "write it in a `brush`, which paints the world in the editor"
            } else {
                "write it in a `gizmo for` the component, which draws handles in the editor"
            }),
        );
        return None;
    }
    if let Some(name) = h.request() {
        if sig.is_block() || sig.is_item() {
            diags.push(Diagnostic::error(
                "P0458",
                name.range,
                format!(
                    "a request to {} isn't built in this compiler yet",
                    if sig.is_item() { "an item" } else { "a block" }
                ),
            ));
            return None;
        }
        return request_sig(sig, members, h, name, member_index, cx, diags);
    }
    // An item hears its own events, `equipped`, `unequipped` and `load`, by their
    // short names, and no timer: it starts a task instead [O6; items-1].
    if sig.is_item() {
        let heard_words: Vec<&str> = h.event().iter().map(|t| t.text.as_str()).collect();
        let heard = heard_words.join(".");
        if heard == "every" {
            diags.push(
                Diagnostic::error(
                    "P0872",
                    h.event_range(),
                    "items have no `on every`: `start` a task in `on equipped`, and it ends on unequip",
                )
                .help("a task an item starts belongs to the item, and stops when it does"),
            );
            return None;
        }
        // A press or a release of an action is heard by the item it is pressed for:
        // a predicted handler on both machines, a plain one on the server, in the
        // press's own reaction [items-1, R8]. The end of a motion is heard, as a
        // predicted handler, by the item whose reaction started the motion, for
        // that item alone (owner, 2026-12-05, Q42).
        if !matches!(heard.as_str(), "press" | "release" | "entity.motion.ended")
            && prelude.event(&format!("Item.{heard}")).is_none()
        {
            let known: Vec<&str> = prelude
                .events
                .iter()
                .filter_map(|e| e.name.strip_prefix("Item."))
                .collect();
            let mut d = Diagnostic::error(
                "P0873",
                h.event_range(),
                format!("an item hears only its own events: `on {heard}` is not one"),
            )
            .help(format!("events an item hears: {}", known.join(", ")));
            if let Some(close) = closest(&heard, known.iter().copied()) {
                d = d.fix(format!("change it to `{close}`"), h.event_range(), close);
            }
            diags.push(d);
            return None;
        }
    }
    let words = h.event();
    let event_name: Vec<&str> = words.iter().map(|t| t.text.as_str()).collect();
    let event_name = event_name.join(".");
    let range = h.event_range();
    // An event of something of the host's the component needs (`on mover.arrived`,
    // with `needs mover: PathFollower`) is the host's event of that name.
    let (words, event_name) = match words.as_slice() {
        [need, ev] => match sig
            .needs
            .iter()
            .find(|n| n.name == need.text && host_part(prelude, &n.component))
        {
            Some(n) => (vec![*ev], format!("{}.{}", n.component, ev.text)),
            None => (words, event_name),
        },
        _ => (words, event_name),
    };
    // `on settings_changed` [dec:71-76] is heard for the component's own settings:
    // one with none hears nothing.
    if let [_] = words.as_slice()
        && event_name == "settings_changed"
        && sig.settings.is_empty()
        && prelude.event("settings_changed").is_some()
    {
        diags.push(
            Diagnostic::error(
                "P0501",
                range,
                format!(
                    "`{component}` has no settings, so `settings_changed` never comes"
                ),
            )
            .help("a component hears it when one of its own `let` settings is tuned, reset, given a new default or cleared"),
        );
        return None;
    }
    // `on tick` [T5; dec:803, 831-832]: a timer whose interval is one tick, so an
    // entity's code runs on every tick its entity is in the world.
    if let ([_], None) = (words.as_slice(), h.interval())
        && event_name == "tick"
        && prelude.event("tick").is_none()
        && sig.events.iter().all(|e| e.name != "tick")
    {
        if let Some(p) = h.predicted() {
            diags.push(predicted_on_wrong_event(p.range, &event_name));
        }
        if sig.is_block() {
            diags.push(
                Diagnostic::error(
                    "P0475",
                    range,
                    "a block has no `on tick`: its timers run at an interval the engine keeps",
                )
                .help("write how often it runs: `on every 1t`, or `on every 0.05s`"),
            );
            return None;
        }
        if sig.client.is_some() {
            diags.push(client_hears(range, "tick"));
            return None;
        }
        if let Some(p) = h.params().next() {
            diags.push(
                Diagnostic::error("P0506", p.range(), "`on tick` is given nothing")
                    .help("write `on tick { … }`"),
            );
        }
        return Some(HandlerSig {
            event: event_name,
            event_id: BindingId(0),
            script: None,
            event_range: range,
            params: Vec::new(),
            qualified: format!("{component}.tick"),
            member_index,
            predicted: None,
            action: None,
            source: None,
            every: Some("tick".to_string()),
            block_timer: None,
            request: None,
        });
    }
    // `on start` [D5]: once, when the component first exists on its entity (a
    // spawn, an add, a reload that adds it), on the engine's starting row of a
    // timer of its own. A copy a save restores has started already, and doesn't.
    if let ([_], None) = (words.as_slice(), h.interval())
        && event_name == "start"
        && prelude.event("start").is_none()
        && sig.events.iter().all(|e| e.name != "start")
    {
        if let Some(p) = h.predicted() {
            diags.push(predicted_on_wrong_event(p.range, &event_name));
        }
        if sig.is_block() {
            diags.push(
                Diagnostic::error(
                    "P0475",
                    range,
                    "a block has no `on start`: its cells start at its block type's values",
                )
                .help("a block's code runs from its timers and the events its type hears"),
            );
            return None;
        }
        if sig.client.is_some() {
            diags.push(client_hears(range, "start"));
            return None;
        }
        if let Some(p) = h.params().next() {
            diags.push(
                Diagnostic::error("P0506", p.range(), "`on start` is given nothing").help(
                    "write `on start { … }`: the component's own vars and `entity` are there",
                ),
            );
        }
        return Some(HandlerSig {
            event: event_name,
            event_id: BindingId(0),
            script: None,
            event_range: range,
            params: Vec::new(),
            qualified: format!("{component}.start"),
            member_index,
            predicted: None,
            action: None,
            source: None,
            every: Some("start".to_string()),
            block_timer: None,
            request: None,
        });
    }
    // A timer: `on every 0.5s` [T5]. How often is checked with its code.
    if let ([_], Some(how_often)) = (words.as_slice(), h.interval())
        && event_name == "every"
    {
        if let Some(p) = h.predicted() {
            diags.push(predicted_on_wrong_event(p.range, &event_name));
        }
        // `~` and `chance:` are a block's timers' [B4]; an entity's run exactly.
        if !sig.is_block()
            && let Some(at) = h.every_random().map(|t| t.range).or(h.chance_range())
        {
            diags.push(
                Diagnostic::error(
                    "P0451",
                    at,
                    "a component's `on every` runs exactly: `~` and `chance:` are for a block's timers",
                )
                .help("write how often it runs: `on every 8min`"),
            );
        }
        // Named by how often as written, its form included: `every ~8min` and
        // `every 8min` are two timers [B4].
        let mut text = site_words(how_often.0);
        if h.every_random().is_some() {
            text = format!("~{text}");
        }
        if let Some(c) = h.chance() {
            text = format!("{text}, chance: {}", site_words(c.0));
        }
        return Some(HandlerSig {
            event: event_name,
            event_id: BindingId(0),
            script: None,
            event_range: range,
            params: Vec::new(),
            qualified: format!("{component}.every {text}"),
            member_index,
            predicted: None,
            action: None,
            source: None,
            every: Some(text),
            block_timer: if sig.is_block() {
                let form = crate::blocks::timer_form(h, sig);
                if form.is_none() {
                    diags.extend(crate::blocks::timer_refused(h, sig, how_often.range()));
                } else {
                    diags.extend(crate::blocks::timer_fixed(h, sig));
                    diags.extend(
                        form.as_ref()
                            .and_then(|f| crate::blocks::chance_in_if(h, sig, f)),
                    );
                }
                form
            } else {
                None
            },
            request: None,
        });
    }
    // A script event: of a component this one needs (`on hinge.opened`), or its own
    // (`on changed`) [T7].
    // A placed thing a setting points at that carries one of the mod's components
    // raises that component's events: `on start_button.pressed` [T7].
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
        [need, ev] if need.text != REALM => sig
            .needs
            .iter()
            .find(|n| n.name == need.text)
            .map(|n| (n.component.clone(), ev.text.clone())),
        // `on realm.happened`: an event one of the mod's realm components raises on
        // the realm, which [`realm_events`] finds once every component is known
        // [O8, Q3; rung 13].
        [r, ev] if r.text == REALM => Some((REALM.to_string(), ev.text.clone())),
        [ev] if prelude.event(&ev.text).is_none() && prelude.event(&event_name).is_none() => sig
            .events
            .iter()
            .any(|e| e.name == ev.text)
            .then(|| (sig.name.clone(), ev.text.clone())),
        _ => None,
    };
    // `on Watched.changed(thing: Watched)`: the event of a trait other mods can
    // name, heard from whatever offers it, in any mod; the handler is given the
    // thing that raised it [X3; crossmod-1 E1].
    let script = script.or_else(|| match words.as_slice() {
        [tr, ev] => prelude
            .traits
            .iter()
            .find(|t| {
                t.name == tr.text
                    && (prelude.is_foreign(&t.name) || prelude.publics.contains(&t.name))
            })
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
                filter: (written == Some(Ty::Player)).then_some(Ty::Player),
                with: p
                    .ty()
                    .map(|t| cx.prelude.with_of(t).into_iter().map(|(w, _)| w).collect())
                    .unwrap_or_default(),
                with_at: p.ty().map_or(pn.range.end, |t| t.range().end),
                with_ranges: p
                    .ty()
                    .map(|t| cx.prelude.with_of(t).into_iter().map(|(_, r)| r).collect())
                    .unwrap_or_default(),
                default: None,
                held: None,
            });
        }
        if let Some(p) = h.predicted() {
            diags.push(predicted_on_wrong_event(p.range, &event_name));
        }
        return Some(HandlerSig {
            event: event_name.clone(),
            event_id: BindingId(0),
            script: Some(script),
            event_range: range,
            params,
            qualified: format!("{component}.{event_name}"),
            member_index,
            predicted: None,
            action: None,
            source,
            every: None,
            block_timer: None,
            request: None,
        });
    }
    // A block hears the host's events of a block (`Block.use`, `Block.catch_up`)
    // by their short names, and nothing an entity hears [B1, B5]; a component
    // never hears a block's.
    let found = if sig.is_block() {
        prelude.event(&format!("Block.{event_name}"))
    } else if sig.is_item()
        && !matches!(
            event_name.as_str(),
            "press" | "release" | "entity.motion.ended"
        )
    {
        prelude.event(&format!("Item.{event_name}"))
    } else if event_name.starts_with("Block.") || event_name.starts_with("Item.") {
        None
    } else {
        prelude.event(&event_name)
    };
    let Some(event) = found else {
        let known: Vec<&str> = prelude
            .events
            .iter()
            .filter_map(|e| match e.name.strip_prefix("Block.") {
                Some(short) if sig.is_block() => Some(short),
                None if !sig.is_block() && !e.name.starts_with("Item.") => Some(e.name.as_str()),
                _ => None,
            })
            .collect();
        let mut d = Diagnostic::error("P0501", range, format!("there is no event `{event_name}`"));
        if let Some(close) = closest(&event_name, known.iter().copied()) {
            d = d.help(format!("did you mean `{close}`?")).fix(
                format!("change it to `{close}`"),
                range,
                close,
            );
        } else {
            d = d.help(format!(
                "events a {} hears: {}",
                if sig.is_block() { "block" } else { "component" },
                known.join(", ")
            ));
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
            diags.push(Diagnostic::error(
                "P0502",
                p.range(),
                format!(
                    "`{event_name}` gives {} value(s); there is nothing for `{}`",
                    event.params.len(),
                    pname.text
                ),
            ));
            continue;
        };
        lower_name_check(pname, diags);
        mod_name_check(cx.prelude, pname, diags);
        param_clash(sig, members, pname, h.body().map(|b| b.syntax()), diags);
        let base = ep.ty;
        let with: Vec<String> = p
            .ty()
            .map(|t| cx.prelude.with_of(t).into_iter().map(|(w, _)| w).collect())
            .unwrap_or_default();
        let with_at = p.ty().map_or(pname.range.end, |t| t.range().end);
        let with_ranges: Vec<TextRange> = p
            .ty()
            .map(|t| cx.prelude.with_of(t).into_iter().map(|(_, r)| r).collect())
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
                Some(Ty::Player) if base == Ty::Entity => (Ty::Player, Some(Ty::Player)),
                Some(t) => {
                    diags.push(Diagnostic::error(
                        "P0503",
                        tn.range,
                        format!(
                            "`{event_name}`'s {} is {}, so it can't be {}",
                            ep.name,
                            a_type(prelude, base),
                            a_type(prelude, t)
                        ),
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
    let predicted = h.predicted().map(|t| t.range);
    if let Some(p) = predicted
        && !matches!(
            event_name.as_str(),
            "press" | "release" | "entity.motion.ended"
        )
    {
        diags.push(predicted_on_wrong_event(p, &event_name));
    }
    // The end of a motion reaches scripts as the predicted reaction it chains to
    // [P2, P4].
    if predicted.is_none() && event_name == "entity.motion.ended" {
        diags.push(
            Diagnostic::error(
                "P0839",
                h.keyword().map_or(range, |k| k.range),
                format!("this compiler runs `on {event_name}` only as a predicted handler"),
            )
            .help("a motion predicted code started ends on both machines: `predicted on entity.motion.ended`")
            .fix(
                "Add predicted",
                TextRange::empty(h.keyword().map_or(range.start, |k| k.range.start)),
                "predicted ".to_string(),
            ),
        );
    }
    // A press or a release without `predicted` is server code, as code is by
    // default [P2]: it runs once, on the server, for the body of the player who
    // pressed. A release's handler is given how long the key was held, as the
    // predicted one is: its relay passes it on [items-screens-1].
    // Client code hears the frame; the frame is client code's [P6]. It hears this
    // machine's own presses too, once per input tick: a Local action's, and a
    // Simulation one's as the player pressed it here [P1, D5; client-team, E2].
    match (sig.client.is_some(), event_name.as_str()) {
        (false, "frame") => diags.push(
            Diagnostic::error(
                "P0852",
                range,
                "`frame` is client code's: it runs on every machine that sees the entity",
            )
            .help("put it in a `client component`, which only changes how things look"),
        ),
        (true, "frame") => {}
        // The device the player is using changed: heard on their own machine, in
        // the frame it changed [tier 1].
        (false, "device_changed") => diags.push(
            Diagnostic::error(
                "P0852",
                range,
                "`device_changed` is client code's: it is the device of the player's own machine",
            )
            .help("put it in a `client component`, which hears it on the player's machine"),
        ),
        (true, "device_changed") => {}
        (true, "press" | "release") => {
            if let Some(p) = predicted {
                diags.push(
                    Diagnostic::error(
                        "P0516",
                        p,
                        format!(
                            "client code's `on {event_name}` is this machine's own: nothing is predicted for the server"
                        ),
                    )
                    .help("a press the server hears too is a server component's `predicted on press`"),
                );
            }
            if let Some(held) = params.first() {
                diags.push(
                    Diagnostic::error(
                        "P0517",
                        held.name_range,
                        format!(
                            "client code's `on {event_name}` is given no `{}`: it hears the edge of this machine's input tick",
                            held.name
                        ),
                    )
                    .help("count the frames it is held in `on frame` with `me.input.held(@…)`"),
                );
                for p in &mut params {
                    p.ty = Ty::Error;
                }
            }
        }
        (true, _) => diags.push(client_hears(range, &event_name)),
        _ => {}
    }
    // A Local action is client code's alone (dec:1243-1244) [P1; client-team].
    if sig.client.is_none()
        && let Some(a) = action
            .as_deref()
            .filter(|a| cx.assets.has(a, "action_local"))
    {
        diags.push(local_action(range, a, &format!("on {event_name}")));
    }
    let qualified = match &action {
        Some(a) => format!("{component}.{event_name}@{a}"),
        None => format!("{component}.{event_name}"),
    };
    Some(HandlerSig {
        event: event_name.clone(),
        event_id: event.id,
        script: None,
        event_range: range,
        params,
        qualified,
        member_index,
        predicted,
        action,
        source: None,
        every: None,
        request: None,
        block_timer: None,
    })
}

/// A value a request carries as it is: a number, a bool, a string or an enum case
/// [A7].
fn request_plain(ty: Ty) -> bool {
    matches!(ty, Ty::Int | Ty::Float | Ty::Bool | Ty::Str | Ty::Enum(_))
}

/// A place or a thing a request may carry [D1]: a `Vec3` (three finite numbers), a
/// `BlockPos` (three whole numbers) or an `Entity` (sent as the id its sender's
/// client knows it by, and found again on arrival in that client's view). Neither
/// optional nor with a default in this compiler.
pub fn request_place(ty: Ty) -> bool {
    match ty {
        Ty::Entity => true,
        Ty::Host(h) => matches!(h.repr, crate::ty::Repr::Point | crate::ty::Repr::BlockPos),
        _ => false,
    }
}

/// Where a record a request carries is found [rung 13, spec 1.11]: a kind's root,
/// whose id is its entry's key, or a record directly in one (a field, or a list
/// field, of the root), whose full id is `<entry key>/<id>`. The kind, and the
/// root's field (none for the root itself). One place only: a record found in two
/// would say neither.
pub fn request_record(prelude: &HostPrelude, ty: Ty) -> Option<(usize, Option<usize>)> {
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
fn request_default(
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
    match written(d, Some(ty), cx.prelude, diags) {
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
/// [`request_default`]'s (P0512).
fn param_default(
    d: ast::Expr<'_>,
    ty: Ty,
    cx: &ItemCx<'_>,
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
    match written(d, Some(ty), cx.prelude, diags) {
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
                        a_type(cx.prelude, ty)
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
fn request_sig(
    sig: &ComponentSig,
    members: &[(String, TextRange)],
    h: ast::Handler<'_>,
    name: &SyntaxToken,
    member_index: usize,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> Option<HandlerSig> {
    let component = &sig.name;
    let range = h.event_range();
    let event = format!("request {}", name.text);
    if let Some(p) = h.predicted() {
        diags.push(predicted_on_wrong_event(p.range, &event));
    }
    if sig.client.is_some() {
        diags.push(client_hears(range, &event));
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
            (0, None | Some(Ty::Player)) => Ty::Player,
            (0, Some(_)) => {
                diags.push(request_sender(&name.text, at));
                Ty::Error
            }
            (_, Some(t)) if request_plain(t) || request_place(t) => t,
            // One that may be left out or sent as none [rung 13].
            (_, Some(t @ Ty::Opt(inner))) if request_plain(*inner) => t,
            // A data record, sent as its full id and found in its kind's entries
            // [rung 13, spec 1.11].
            (_, Some(t @ Ty::Struct(_))) if request_record(cx.prelude, t).is_some() => t,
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
            (Some(d), _) if request_place(ty) => {
                diags.push(Diagnostic::error(
                    "P0512",
                    d.range(),
                    "a place or an entity a request carries takes no default: it is always sent",
                ));
                None
            }
            (Some(d), _) => request_default(d, ty, cx, diags),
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
                .map(|t| cx.prelude.with_of(t).into_iter().map(|(w, _)| w).collect())
                .unwrap_or_default(),
            with_at: p.ty().map_or(pn.range.end, |t| t.range().end),
            with_ranges: p
                .ty()
                .map(|t| cx.prelude.with_of(t).into_iter().map(|(_, r)| r).collect())
                .unwrap_or_default(),
            default,
            held: None,
        });
    }
    if params.is_empty() {
        diags.push(request_sender(&name.text, range));
    }
    Some(HandlerSig {
        event: event.clone(),
        event_id: BindingId(0),
        script: None,
        event_range: range,
        params,
        qualified: format!("{component}.{event}"),
        member_index,
        predicted: None,
        action: None,
        source: None,
        every: None,
        request: Some(name.text.clone()),
        block_timer: None,
    })
}

/// A request's first parameter is not who sent it.
fn request_sender(name: &str, at: TextRange) -> Diagnostic {
    Diagnostic::error(
        "P0513",
        at,
        format!(
            "a request's first value is the player who sent it: `on request {name}(player: Player, …)`"
        ),
    )
}

/// `predicted` on an event the player's machine can't predict [P2].
fn predicted_on_wrong_event(at: TextRange, event: &str) -> Diagnostic {
    Diagnostic::error(
        "P0830",
        at,
        format!("`{event}` can't be predicted: only `on press`, `on release` and `on entity.motion.ended` run on the player's machine"),
    )
    .help("other events, `use` among them, run on the server; remove `predicted`")
    .fix("Remove predicted", TextRange::new(at.start, at.end + 1), String::new())
}

/// The candidate nearest `word` by edit distance, if it is near enough to be a typo.
pub fn closest<'a>(word: &str, candidates: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut best: Option<(usize, &str)> = None;
    for c in candidates {
        let d = distance(word, c);
        if d <= 2.max(word.len() / 3) && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, c));
        }
    }
    best.map(|(_, c)| c)
}

fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let cur = row[j];
            row[j] = (row[j] + 1)
                .min(row[j - 1] + 1)
                .min(prev + usize::from(a[i - 1] != b[j - 1]));
            prev = cur;
        }
    }
    row[b.len()]
}

/// A member editor code can't have [E1 to E6]: said at its first word.
/// A member an item can't have [items-1]: `needs` or an event of its own.
fn item_member(member: Member<'_>) -> Diagnostic {
    let (what, at) = match member {
        Member::Needs(n) => ("a `needs`", n.syntax().range),
        Member::Event(e) => ("events of its own", e.syntax().range),
        _ => ("this", TextRange::default()),
    };
    Diagnostic::error(
        "P0880",
        at,
        format!("an item has no {what} in this compiler yet"),
    )
    .help("an item keeps vars and settings, and hears `equipped`, `unequipped` and `load`")
}

/// Whether an item var of type `ty` can be kept on a stack (as an item field type):
/// numbers, quantities, text, enums, places, assets, records and collections of them;
/// never an entity, a player, a held value or a task [items-1, P0877].
pub fn item_keepable(ty: Ty) -> bool {
    use crate::ty::Repr;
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
        | Ty::Moment
        | Ty::TimeOfDay
        | Ty::Enum(_)
        | Ty::Error => true,
        Ty::Host(h) => matches!(h.repr, Repr::Asset | Repr::Point | Repr::BlockPos),
        Ty::Opt(inner) | Ty::List(inner) => item_keepable(*inner),
        Ty::Map(kv) => item_keepable(kv.0) && item_keepable(kv.1),
        Ty::Struct(st) => st.fields.iter().all(|(_, t)| item_keepable(*t)),
        Ty::Payload(p) => p
            .cases
            .iter()
            .flat_map(|c| c.1.iter())
            .all(|(_, t)| item_keepable(*t)),
        _ => false,
    }
}

/// Whether a value of `ty` merges by `.mean`, `.min` and `.max`: a number.
fn item_number(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::Int
            | Ty::Float
            | Ty::Angle
            | Ty::Time
            | Ty::Distance
            | Ty::Speed
            | Ty::Acceleration
            | Ty::Spin
            | Ty::Rate
            | Ty::Moment
            | Ty::TimeOfDay
            | Ty::Error
    )
}

/// An item var's merge rule, checked [items-1, R2], and its type checked as one a
/// stack keeps [P0877].
fn item_var(
    v: ast::VarMember<'_>,
    var: &VarSig,
    prelude: &HostPrelude,
    diags: &mut Vec<Diagnostic>,
) -> MergeRule {
    if !item_keepable(var.ty) {
        diags.push(
            Diagnostic::error(
                "P0877",
                v.ty().map_or(var.name_range, |t| t.range()),
                format!(
                    "a stack can't keep {}: an item var holds numbers, text, enums, places, \
                     assets, records and lists of them",
                    a_type(prelude, var.ty)
                ),
            )
            .help("an entity or a player stays with its component: keep it on the holder's"),
        );
    }
    let Some(word) = v.merge_rule() else {
        return MergeRule::Keep;
    };
    let rule = match word.text.as_str() {
        "keep" => MergeRule::Keep,
        "mean" => MergeRule::Mean,
        "min" => MergeRule::Min,
        "max" => MergeRule::Max,
        "equal" => MergeRule::Equal,
        other => {
            let mut d = Diagnostic::error(
                "P0874",
                word.range,
                format!(
                    "there is no merge rule `.{other}`: `.keep`, `.mean`, `.min`, `.max` or `.equal`"
                ),
            );
            if let Some(c) = closest(other, ["keep", "mean", "min", "max", "equal"].into_iter()) {
                d = d.fix(format!("change it to `.{c}`"), word.range, c.to_string());
            }
            diags.push(d);
            return MergeRule::Keep;
        }
    };
    if matches!(rule, MergeRule::Mean | MergeRule::Min | MergeRule::Max) && !item_number(var.ty) {
        diags.push(
            Diagnostic::error(
                "P0874",
                word.range,
                format!(
                    "`.mean`, `.min` and `.max` merge numbers; `{}` is {}",
                    var.name,
                    a_type(prelude, var.ty)
                ),
            )
            .help("`.keep` keeps the value of the stack merged into; `.equal` keeps stacks apart"),
        );
    }
    if rule == MergeRule::Equal && var.audience == Audience::Server {
        diags.push(
            Diagnostic::error(
                "P0875",
                word.range,
                format!(
                    "`.equal` makes `{}` decide whether stacks merge, so the player's machine \
                     must see it: make it `sync var`",
                    var.name
                ),
            )
            .help("the player's machine predicts merges, and sees only synced vars"),
        );
    }
    rule
}

fn editor_member(sig: &ComponentSig, member: Member<'_>, keyword: Option<TextRange>) -> Diagnostic {
    let (word, at) = match member {
        Member::Var(v) => ("var", v.syntax().tokens().next().map(|t| t.range)),
        Member::Setting(x) => ("let", x.syntax().tokens().next().map(|t| t.range)),
        Member::Needs(n) => ("needs", n.syntax().token_text("needs").map(|t| t.range)),
        Member::Event(e) => ("event", e.syntax().token_text("event").map(|t| t.range)),
        Member::Upgrade(u) => ("upgrade", u.keyword().map(|t| t.range)),
        Member::Fn(f) => ("fn", f.syntax().token_text("fn").map(|t| t.range)),
        Member::Handler(h) => ("on", h.keyword().map(|t| t.range)),
    };
    let at = at.or(keyword).unwrap_or(sig.name_range);
    let d = Diagnostic::error(
        "P0940",
        at,
        if sig.is_brush() {
            format!(
                "a brush has no `{word}`: it keeps nothing between strokes and runs on no entity"
            )
        } else {
            format!(
                "`{}` has no `{word}` of its own: it reads its component's",
                sig.name
            )
        },
    );
    if sig.is_brush() {
        d.help("a brush has settings (its options in Tool Options), `on stroke`, `fn cell` and functions")
    } else {
        d.help("a gizmo has `on draw` and functions; its handles set the component's settings")
    }
}
