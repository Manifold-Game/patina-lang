//! The glue between Manifold and a Patina module, as PIR: the exports the engine
//! calls, the declared handler system that takes entity events and runs each in its
//! own nested run, the dispatch that loads a run's components into their frames, and
//! the lowering of host instructions (bindings and faults) onto the host's imports
//! through the canonical ABI.

use crate::kinds::ManifoldKinds;
use std::collections::{BTreeMap, BTreeSet};

use patina_host::HostBundle;
use patina_host::schema::{Payload, Prim, Ty as STy};
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::FrameLayout;
use patina_ir::{
    BinOp, Callee, Export, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy,
    host_ops, runtime,
};
use patina_sema::{Const, HandlerSig, Ty, UnitSig};
use patina_wasm::abi::{self, CoreSig, Types};
use wit_parser::Resolve;

use crate::bindings::{Lowering, Resolved};
use crate::codec::{self, Skips, read_varint, read_varint32};
use crate::decls::Part;

pub const SYSTEM_ENTITY: &str = "entity_events";
pub(crate) const FIND_PLAYER: &str = "patina.host.find_player";
/// `given_lift(handle, id, section, section_len, slot) -> held`: a gift's stack,
/// lifted from where it landed [H6].
const GIVEN_LIFT: &str = "patina.host.given.lift";
pub(crate) const FAULT: &str = "patina.host.fault";
/// `patina.host.report(reason, len, site, subject)`: a problem the run reports and
/// goes on (`diagnostics.report`, E8): client code's faults [rung 14].
pub(crate) const REPORT: &str = "patina.host.report";
const INVENTORY_HAS: &str = "patina.host.inventory.has";
const INVENTORY_COUNT: &str = "patina.host.inventory.count";
const TURN_PART: &str = "patina.host.part.turn";
const PLAY_SOUND: &str = "patina.host.entity.play_sound";
pub(crate) const POST: &str = "patina.rt.post";

pub struct Glue<'a> {
    pub bundle: &'a HostBundle,
    pub types: Types<'a>,
    pub resolved: &'a Resolved,
    pub mod_id: &'a str,
    /// The namespace the mod keys its components, parts and events in [K1]: its
    /// `mod.toml`'s `namespace`, else `mod_id`.
    pub key_ns: &'a str,
    /// Where each dependency keys what it declares, by mod id, where that is not
    /// its id [K1].
    pub key_namespaces: BTreeMap<String, String>,
    /// Each dependency's component by name, with its base part's type id: what a
    /// component of the mod may need on its entity [K2a].
    pub foreign_types: BTreeMap<String, u64>,
    /// The global the handler system keeps its bundle handle in, for calls on
    /// other entities.
    pub bundle_global: patina_ir::GlobalId,
    /// The mod's amount types, by index (`#i` in PIR).
    pub amounts: Vec<String>,
    /// The handler system logs the entity ops the apply pass refused.
    pub logs_refusals: bool,
    /// Code of the mod pauses woken by a change to a part (`task_rt::WATCH`)
    /// [I5]: the task state holds the watches after its fields, and a pause
    /// carries them. A mod with none has the code it always had.
    pub watches: bool,
    /// Code of the mod waits for an event (`task_rt::ON_EVENT`) [I4c]: the task
    /// state holds the event a resume came of and the pause's events after its
    /// fields ([`crate::event_waits`]), and a pause with events is `pause-on`. A
    /// mod with none has the code it always had.
    pub events: bool,
    /// Code of the mod calls a dependency's function that waits
    /// (`task_rt::ON_SIGNAL`) [crossmod-1 W]: the task state holds the signal its
    /// pause waits on and the one a resume came of after the events' room
    /// ([`crate::event_waits::SIGNAL_KEY`]), and a pause carries its signal. A mod
    /// with none has the code it always had.
    pub call_waits: bool,
    /// The mod answers another mod's call of a function that waits
    /// ([`patina_sema::waiting`]) [crossmod-1 W]: the task state holds the task
    /// being resumed and whether its code ended it.
    pub serves_waits: bool,
    /// Code of the mod waits for a fill (`wait world.fill`): a woken `FillDone` is
    /// kept by its job [world-fill]. A mod with none has the code it always had.
    pub fills: bool,
    /// The prelude's `Area`'s flat values: what an area's read takes [TIER-2 A1].
    pub area: Vec<ValTy>,
    /// Manifold's `Entity` and `Player`, the handles its profile declares (the
    /// carrier and the carrier narrowed), as the prelude numbers them.
    pub entity: Ty,
    pub player: Ty,
    /// The mod's components its data lists for a realm's scope, by their snake
    /// names: they hear `player_joined` on the player's realm's carrier [O8].
    pub realm_listed: BTreeSet<String>,
    /// The global holding a predicted run's state block (0 outside one).
    pub pred_global: patina_ir::GlobalId,
    /// Whether any run of the mod reads only some of a component's parts
    /// (`frames::Touch`): a part's record may then say the run does not own it,
    /// and the write-back and the re-read look. A mod with no such run has the
    /// code it always had.
    pub part_states: bool,
    /// The loads of some of a component's parts that entries asked for: the
    /// component, the parts read, the parts written back.
    pub some_loads: std::cell::RefCell<std::collections::BTreeSet<(usize, u32, u32)>>,
    /// The components whose `sync(owner)` vars client code reads: a load of their
    /// owner's part that only reads it also notes whether the entity carries it,
    /// which the read asks (`frames::Glue::owners_fn`). A mod with no such read has
    /// the loads it always had.
    pub owner_reads: std::cell::RefCell<std::collections::BTreeSet<usize>>,
    /// The events with values that code emits: the component and the event. Each
    /// gets a function that writes its values out and raises it ([`emit_name`]).
    pub emits: std::cell::RefCell<std::collections::BTreeSet<(String, String)>>,
    /// The events marked `sync`: the component and the event. Each raise of one
    /// is sent to players' machines too ([`crate::glue_ext::EMIT_SYNC`]) [C9].
    pub synced: std::collections::BTreeSet<(String, String)>,
    /// In a mod with timers (`on every`): what its timer system and its timers'
    /// code share ([`crate::timers`]). A mod with none has no code for any.
    pub timers: Option<crate::timers::TimerState>,
    /// The run's draws so far (`random`), when the mod draws: two draws at one
    /// place in one run differ by it, and each run starts it again [T4].
    pub draws: std::cell::RefCell<Option<patina_ir::GlobalId>>,
    /// What the client frame system and client code share ([`crate::client`]), made
    /// when the mod has client code [P6; rung 14].
    pub client: std::cell::RefCell<Option<crate::client::ClientState>>,
    /// The frame's labels so far, made when client code draws words: the engine
    /// takes at most [`crate::client::MOST_LABELS`] a frame [items-screens-1].
    pub labels: std::cell::RefCell<Option<patina_ir::GlobalId>>,
    /// The device the frame before saw, -1 before the first, made when client code
    /// hears `on device_changed` [tier 1].
    pub device_seen: std::cell::RefCell<Option<patina_ir::GlobalId>>,
    /// Whether the function being lowered is client code's: its `play_cue` plays on
    /// this machine only [items-screens-1].
    pub in_client: std::cell::Cell<bool>,
    /// The mod's client components, by name.
    pub client_components: std::cell::RefCell<Vec<String>>,
    /// The mod's block components, by name: a block's run is in its cell's world,
    /// so its `world` needs no entity's [O8; reach].
    pub block_components: std::cell::RefCell<Vec<String>>,
    /// Whether the function being lowered is a block component's [O8; reach].
    pub in_block: std::cell::Cell<bool>,
    /// The mod's components a block needs that keep items or coins, by name: their
    /// cells are the block's in a block's run ([`crate::block_cells`]) [B3].
    pub block_cells: std::cell::RefCell<BTreeSet<String>>,
    /// Whether the mod's code names a block's own container (`needs storage:
    /// Inventory` in a block): its inventory functions begin with the block's
    /// form ([`crate::block_inventory`]) [B3].
    pub block_inventory: std::cell::Cell<bool>,
    /// The screens the mod knows that are about the world: a close of one is heard
    /// on the world's carrier [C5; items-screens-1].
    pub world_screens: std::cell::RefCell<Vec<String>>,
    /// The creature members' glue the mod calls, each with its memory's shape
    /// ([`crate::creature`]).
    pub creature_fns: std::cell::RefCell<BTreeSet<(crate::creature::Member, String)>>,
    /// The address of a block's run's cell record ([`crate::blocks`]), when the
    /// mod has a block's code that needs it.
    pub cell: std::cell::RefCell<Option<patina_ir::GlobalId>>,
    /// The address of the run's player record (0 in a run nobody caused): whom
    /// the run's edits act as ([`crate::blocks::ACTOR_PEER`]) [B6].
    pub actor: std::cell::RefCell<Option<patina_ir::GlobalId>>,
    /// The mod's code edits as the run's player (`set_block`, `break_block`,
    /// `can_edit`, a fill, a revert): its runs a player caused keep them, and its
    /// started calls carry them [B6]. A mod with none has the code it always had.
    pub acts: bool,
    /// The entity whose world and realm `world` and `realm` were last used of in the
    /// run (its handle; 0 before one is) [O8; reach]: [`crate::blocks`]'s
    /// `run_space` asks the engine which world it is in.
    /// Its two halves, low then high: a global holds an `i32`.
    pub here: std::cell::RefCell<Option<(patina_ir::GlobalId, patina_ir::GlobalId)>>,
    /// The record of the stack an item's run is about [items-1].
    pub item_rec: std::cell::RefCell<Option<patina_ir::GlobalId>>,
    /// The mod's block types, by name: what one emits is raised on its cell [E8].
    pub blocks: BTreeSet<String>,
    /// The holders (by index) whose code reads a setting while it runs.
    pub settings_read: BTreeSet<usize>,
    /// Each enum case's summed value: the enum, the case, the value's place
    /// (`HostPrelude::case_sums`) [rung 13, E4].
    pub case_sums: Vec<(Ty, u16, u16)>,
    /// Where a summed record's total is while its handlers run (0: the record
    /// being handled is not summed), made the first time a handler can hear one.
    pub sum_at: std::cell::RefCell<Option<patina_ir::GlobalId>>,
    /// The mod's script events (by full key) that carry a value whose case sums:
    /// their raises may arrive summed (`ScriptEventSummed`, E4).
    pub summed_keys: BTreeSet<String>,
    /// The amount types of [`Self::amounts`] that are a dependency's, by index,
    /// each with its mod [X4; rung 13].
    pub amount_owners: Vec<(usize, String)>,
    /// Every memory kind's value type, by key: a tick's and a list's memory is
    /// written as its kind declares [H6; creatures-1].
    pub memory_types: BTreeMap<String, patina_sema::brains::MemoryType>,
    /// The events a brain hears, by component and event: the names the brain files
    /// write for each, which an `emit` of it raises on the brain too [H6].
    pub brain_events: BTreeMap<(String, String), Vec<String>>,
    /// The events of traits other mods can name that each component offering one
    /// raises, by component and event: the component's offer id and the trait's
    /// key, for each trait that promises the event. An `emit` of one raises the
    /// trait's event too, which any mod may hear [X3; crossmod-1 E1]. Empty on an
    /// engine without `trait_events`.
    pub trait_raises: BTreeMap<(String, String), Vec<(u64, String)>>,
    /// The events of [`Self::trait_raises`] that code emits.
    pub trait_emits: std::cell::RefCell<BTreeSet<(String, String)>>,
}

/// What [`Glue::lower_host`] found the module uses.
#[derive(Default)]
pub struct Used {
    pub amounts: bool,
    /// A map entry's item or coins is put in its cell [A5]: its own glue.
    pub cells: bool,
    /// A block-held component's cell op: the block forms ([`crate::block_cells`]).
    pub block_cells: bool,
    pub emit: bool,
    pub runs: bool,
    pub submit: bool,
    pub fail: bool,
    pub fault: bool,
    /// A draw from the world's seed [T4].
    pub random: bool,
    /// A block's properties read and set: the name, whether it is a bool, and
    /// whether it is set [B2].
    pub props: BTreeSet<(String, bool, bool)>,
    /// Properties of blocks read as a type: the type's key, the name, whether it
    /// is a bool [B6; blocks-1].
    pub props_of: BTreeSet<(String, String, bool)>,
}

/// Which event a dispatch handles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DispatchEvent {
    Use,
    Touch,
    /// A script event of the mod, by its full key (`patina-door:hinge.opened`).
    Script(String),
    /// A script event raised by the placed thing a setting points at
    /// (`on start_button.pressed`): the key, and the setting's index. It is heard by
    /// every entity that has the component, each for its own setting's thing.
    From(String, usize),
    /// The entity reached the end of its path (`on mover.arrived`).
    Arrived,
    /// Someone gave the entity items, through its receiver (`on given`) [H6].
    Given,
    /// The entity picked a drop up (`on picked_up`) [rung 13, spec 1.9].
    PickedUp,
    /// The entity's hit killed something (`on killed`), heard on the killer's
    /// side (E3) [rung 13, spec 1.9].
    Killed,
    /// The entity crafted something (`on crafted`), heard on the crafter's side
    /// [base-lib-4, E16].
    Crafted,
    /// The entity placed a block, or broke one (`on block_placed`, `on
    /// block_broken`) [base-lib-4, E16].
    BlockPlaced,
    BlockBroken,
    /// The entity came into a trigger volume, or went out of one (`on
    /// zone_entered`, `on zone_left`), heard on its side: a zone the engine
    /// watches, with no search [Patina 1.0 item 657].
    ZoneEntered,
    ZoneLeft,
    /// The component's settings changed (`on settings_changed`) [dec:71-76].
    SettingsChanged,
    /// What the creature's brain runs changed (`on brain.activity_changed`) [H6;
    /// creatures-1].
    ActivityChanged,
    /// What the running activity is about changed (`on brain.target_changed`)
    /// [creatures-1].
    TargetChanged,
    /// The damage pipeline's event of the entity itself (`on vitals.died`,
    /// `damaged`, `healed`) [base-lib-2].
    Vital(Vital),
    /// A trait's event, by its key (`patina-e2e-vault::Watched.changed`), raised
    /// by whatever offers the trait in any mod; the handler is given the thing
    /// [X3; crossmod-1 E1].
    Trait(String),
    /// The entity came back after being saved away (`on catch_up`): its
    /// component's timer's missed runs and the time away [B5; catchup-countdown].
    CatchUp,
}

/// One of the damage pipeline's events an entity hears about itself, through the
/// `Vitals` host part [base-lib-2].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Vital {
    /// `EntityEvent::Died`: its killer.
    Died,
    /// `EntityEvent::DamageApplied`: the amount, its attacker, the resource left.
    Damaged,
    /// `EntityEvent::HealApplied`: the amount, its healer, the resource left.
    Healed,
    /// `EntityEvent::HitRegion`: where an exact hit landed, the region of the rig
    /// by its key, its attacker and whether it killed [P5; the owner's decision 6,
    /// 2026-12-04].
    Hit,
}

impl Vital {
    /// Its `EntityEvent` variant's name.
    fn payload(self) -> &'static str {
        match self {
            Vital::Died => "Died",
            Vital::Damaged => "DamageApplied",
            Vital::Healed => "HealApplied",
            Vital::Hit => "HitRegion",
        }
    }

    fn word(self) -> &'static str {
        match self {
            Vital::Died => "died",
            Vital::Damaged => "damaged",
            Vital::Healed => "healed",
            Vital::Hit => "hit",
        }
    }
}

impl DispatchEvent {
    /// The script event's key, when it is one.
    pub fn key(&self) -> Option<&str> {
        match self {
            DispatchEvent::Script(k) | DispatchEvent::From(k, _) => Some(k),
            _ => None,
        }
    }
}

/// A component's frame: its parts and layout.
pub struct Frame<'a> {
    pub component: &'a UnitSig,
    pub parts: Vec<Part>,
    pub layout: FrameLayout,
}

/// One component's `use` handlers, ready to dispatch: the one for players and the one
/// for anything, each with its cost label, and the components a run reaches (the
/// component first, then what it needs).
pub struct UseDispatch<'a> {
    pub component: usize,
    pub event: DispatchEvent,
    pub player: Option<(&'a HandlerSig, u32)>,
    pub other: Option<(&'a HandlerSig, u32)>,
    pub reach: Vec<usize>,
    /// A plain press's relay: the presser's body raised it, and its run is theirs
    /// [B6; the owner's Q35, 2026-12-05].
    pub pressed: bool,
}

fn zero(t: ValTy) -> Operand {
    match t {
        ValTy::I32 => i32c(0),
        ValTy::I64 => i64c(0),
        ValTy::F64 => Operand::F64(0),
        ValTy::F32 => Operand::F32(0),
    }
}

/// How a time becomes whole ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Round {
    /// The nearest tick, halves up.
    Nearest,
    /// The first tick at or after the time.
    Up,
}

/// A time in seconds as ticks at `rate` (ticks a second, an `i32`), rounded and
/// kept within `min..=max`: the one place a time is made ticks, so every host
/// call that takes ticks gets a count in the range it takes. A time below `min`
/// ticks is `min`, one past `max` is `max`, and not-a-number is `min`.
pub(crate) fn ticks(
    b: &mut FnBuilder,
    seconds: Operand,
    rate: Operand,
    round: Round,
    min: i64,
    max: i64,
) -> Local {
    let r64 = b.un(UnOp::ExtendU, ValTy::I32, rate);
    let rf = b.un(UnOp::I64ToF64, ValTy::I64, l(r64));
    let x = b.set(
        ValTy::F64,
        Expr::Bin(BinOp::Mul, ValTy::F64, seconds, l(rf)),
    );
    let whole = match round {
        Round::Nearest => {
            let half = b.set(
                ValTy::F64,
                Expr::Bin(BinOp::Add, ValTy::F64, l(x), Operand::F64(0.5f64.to_bits())),
            );
            b.un(UnOp::FFloor, ValTy::F64, l(half))
        }
        Round::Up => b.un(UnOp::FCeil, ValTy::F64, l(x)),
    };
    // Saturating, and 0 for not-a-number.
    let t = b.un(UnOp::F64ToI64, ValTy::F64, l(whole));
    let low = b.bin64(BinOp::LtS, l(t), i64c(min));
    b.if_(l(low), |b| b.assign(t, Expr::Op(i64c(min))));
    let high = b.bin64(BinOp::GtS, l(t), i64c(max));
    b.if_(l(high), |b| b.assign(t, Expr::Op(i64c(max))));
    t
}

/// `values` then zeros, to fill the flat slots `slots`.
pub(crate) fn fill(values: Vec<Operand>, slots: &[ValTy]) -> Vec<Operand> {
    let n = values.len();
    let mut out = values;
    out.extend(slots[n.min(slots.len())..].iter().map(|t| zero(*t)));
    out
}

impl<'a> Glue<'a> {
    pub fn new(
        bundle: &'a HostBundle,
        resolve: &'a Resolve,
        resolved: &'a Resolved,
        mod_id: &'a str,
        bundle_global: patina_ir::GlobalId,
        amounts: Vec<String>,
    ) -> Self {
        Glue {
            bundle,
            types: Types::new(resolve),
            resolved,
            mod_id,
            key_ns: mod_id,
            key_namespaces: BTreeMap::new(),
            foreign_types: BTreeMap::new(),
            bundle_global,
            amounts,
            logs_refusals: false,
            watches: false,
            events: false,
            call_waits: false,
            serves_waits: false,
            fills: false,
            area: Vec::new(),
            entity: Ty::Error,
            player: Ty::Error,
            realm_listed: BTreeSet::new(),
            pred_global: bundle_global,
            part_states: false,
            some_loads: Default::default(),
            owner_reads: Default::default(),
            emits: Default::default(),
            synced: Default::default(),
            timers: None,
            draws: Default::default(),
            client: Default::default(),
            labels: Default::default(),
            device_seen: Default::default(),
            in_client: Default::default(),
            client_components: Default::default(),
            block_components: Default::default(),
            in_block: Default::default(),
            block_cells: Default::default(),
            block_inventory: Default::default(),
            world_screens: Default::default(),
            creature_fns: Default::default(),
            cell: Default::default(),
            actor: Default::default(),
            acts: false,
            here: Default::default(),
            item_rec: Default::default(),
            blocks: BTreeSet::new(),
            settings_read: BTreeSet::new(),
            case_sums: Vec::new(),
            sum_at: Default::default(),
            summed_keys: BTreeSet::new(),
            amount_owners: Vec::new(),
            memory_types: Default::default(),
            brain_events: Default::default(),
            trait_raises: Default::default(),
            trait_emits: Default::default(),
        }
    }

    /// Each case's summed value of enum `ty`, when some case of it sums one.
    pub fn sums_of(&self, ty: Ty) -> Option<Vec<Option<usize>>> {
        let Ty::Payload(pl) = ty else { return None };
        if !self.case_sums.iter().any(|(t, ..)| *t == ty) {
            return None;
        }
        Some(
            (0..pl.cases.len())
                .map(|ci| {
                    self.case_sums
                        .iter()
                        .find(|(t, c, _)| *t == ty && usize::from(*c) == ci)
                        .map(|(_, _, f)| usize::from(*f))
                })
                .collect(),
        )
    }

    /// [`Self::sum_at`], made on first use.
    pub(crate) fn sum_global(&self, m: &mut Module) -> patina_ir::GlobalId {
        *self.sum_at.borrow_mut().get_or_insert_with(|| m.global(0))
    }

    pub(crate) fn iface(&self, name: &str) -> String {
        format!("{name}@{}", self.resolved.version)
    }

    pub(crate) fn import(
        &self,
        m: &mut Module,
        iface: &str,
        func: &str,
    ) -> Result<(Callee, CoreSig), String> {
        let sig = abi::import_sig(self.types.resolve, iface, func)?;
        m.import(sig.import());
        Ok((
            Callee::Import {
                module: sig.module.clone(),
                name: sig.name.clone(),
            },
            sig,
        ))
    }

    /// Check a call's flattened arguments against the host's core signature: a
    /// changed host function is a build error naming it, never a broken module.
    ///
    /// For a host function that cannot refuse. One that answers with a `result`
    /// is a build error here: its caller must read the answer, and says it does by
    /// checking with [`Self::checked_read`] (then [`Self::refuse_unless_ok`], or a
    /// reading of its own that says what a refusal means there). So a new binding
    /// cannot leave a refusal unread without saying so.
    pub(crate) fn checked(
        &self,
        sig: &CoreSig,
        args: &[Operand],
        b: &FnBuilder,
    ) -> Result<(), String> {
        if sig.fallible {
            return Err(format!(
                "the host's {}#{} can refuse, and this compiler's glue does not read its answer (a compiler bug)",
                sig.module, sig.name
            ));
        }
        self.checked_read(sig, args, b)
    }

    /// [`Self::checked`] for a call whose answer the glue reads.
    pub(crate) fn checked_read(
        &self,
        sig: &CoreSig,
        args: &[Operand],
        b: &FnBuilder,
    ) -> Result<(), String> {
        if sig.indirect_params {
            return Err(format!(
                "the host's {}#{} takes its arguments in memory, which this compiler does not pass yet",
                sig.module, sig.name
            ));
        }
        if args.len() != sig.params.len() {
            return Err(format!(
                "the host's {}#{} takes {} core values; this compiler passes {} (update the Manifold backend)",
                sig.module,
                sig.name,
                sig.params.len(),
                args.len()
            ));
        }
        for (a, want) in args.iter().zip(&sig.params) {
            let have = match a {
                Operand::Local(x) => b.f.ty_of(*x),
                Operand::I64(_) => ValTy::I64,
                Operand::F64(_) => ValTy::F64,
                Operand::F32(_) => ValTy::F32,
                _ => ValTy::I32,
            };
            if have != *want {
                return Err(format!(
                    "{}#{}: a {have:?} where the host takes {want:?}",
                    sig.module, sig.name
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn alloc(b: &mut FnBuilder, size: u32, align: i32) -> Local {
        b.call_fn(
            runtime::ALLOC,
            vec![i32c(size as i32), i32c(align)],
            &[ValTy::I32],
        )[0]
    }

    // ---- host bindings ---------------------------------------------------------------

    /// `patina.host.inventory.has(handle, id, key, len) -> bool`: whether any container
    /// the entity carries holds an item of kind `key`. With `sum`,
    /// `patina.host.inventory.count(…) -> i64`: how many they hold in all.
    fn inventory_has(
        &self,
        m: &mut Module,
        containers_of: &(String, String),
        count: &(String, String),
        sum: bool,
    ) -> Result<Function, String> {
        let (of_callee, of_sig) = self.import(m, &containers_of.0, &containers_of.1)?;
        let (count_callee, count_sig) = self.import(m, &count.0, &count.1)?;
        let list = self.types.result_of(&containers_of.0, &containers_of.1)?;
        let elem = self.types.list_element(&list)?;
        let elem_size = self.types.size(&elem);
        let (host_off, host_ty) = self.types.field(&elem, "host")?;
        let entity_case = self.types.case(&host_ty, "entity")?;
        let host_po = self.types.variant_payload(&host_ty)?;
        let host_flat = self.types.flat(&host_ty)?;
        let (bag_off, bag_ty) = self.types.field(&elem, "bag")?;
        let (bag_po, _) = self.types.option_payload(&bag_ty)?;
        let (part_off, part_ty) = self.types.field(&elem, "partition")?;
        let (part_po, part_inner) = self.types.option_payload(&part_ty)?;
        let (hi_off, _) = self.types.field(&part_inner, "high")?;
        let (lo_off, _) = self.types.field(&part_inner, "low")?;
        let count_ret = self.types.result_of(&count.0, &count.1)?;
        let (count_po, _, _) = self.types.result_payload(&count_ret)?;

        let mut b = FnBuilder::new(
            if sum { INVENTORY_COUNT } else { INVENTORY_HAS },
            vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![if sum { ValTy::I64 } else { ValTy::I32 }],
        );
        let block = match sum {
            true => crate::block_inventory::BLOCK_COUNT,
            false => crate::block_inventory::BLOCK_HAS,
        };
        let gives = [if sum { ValTy::I64 } else { ValTy::I32 }];
        self.or_block(m, &mut b, block, 4, &gives);
        let (handle, id, key, len) = (b.param(0), b.param(1), b.param(2), b.param(3));
        let rp = Self::alloc(&mut b, 8, 4);
        let args = vec![l(handle), l(id), l(rp)];
        self.checked(&of_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: of_callee,
            args,
            results: vec![],
        });
        let ptr = b.load(MemTy::I32, l(rp), 0);
        let n = b.load(MemTy::I32, l(rp), 4);
        let cr = Self::alloc(&mut b, self.types.size(&count_ret).max(16), 8);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let total = sum.then(|| b.set(ValTy::I64, Expr::Op(i64c(0))));
        let mut failure = Ok(());
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Mul, l(i), i32c(elem_size as i32));
            let e = b.bin32(BinOp::Add, l(ptr), l(at));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            let disc = b.load(MemTy::U8, l(e), host_off);
            let is_entity = b.bin32(BinOp::Eq, l(disc), i32c(entity_case as i32));
            b.if_(l(is_entity), |b| {
                let ent = b.load(MemTy::I64, l(e), host_off + host_po);
                let eid = b.load(MemTy::I64, l(e), host_off + host_po + 8);
                let bag_has = b.load(MemTy::U8, l(e), bag_off);
                let bag = b.load(MemTy::I64, l(e), bag_off + bag_po);
                let part_has = b.load(MemTy::U8, l(e), part_off);
                let hi = b.load(MemTy::I64, l(e), part_off + part_po + hi_off);
                let lo = b.load(MemTy::I64, l(e), part_off + part_po + lo_off);
                let mut args = fill(vec![i32c(entity_case as i32), l(ent), l(eid)], &host_flat);
                args.extend([
                    l(bag_has),
                    l(bag),
                    l(part_has),
                    l(hi),
                    l(lo),
                    l(key),
                    l(len),
                    l(cr),
                ]);
                if let Err(e) = self.checked_read(&count_sig, &args, b) {
                    failure = Err(e);
                }
                b.emit(Inst::Call {
                    callee: count_callee.clone(),
                    args,
                    results: vec![],
                });
                if let Err(e) = self.refuse_read(
                    b,
                    m,
                    &count_ret,
                    cr,
                    "what the entity carries could not be counted",
                ) {
                    failure = Err(e);
                }
                let c = b.load(MemTy::I64, l(cr), count_po);
                match total {
                    Some(t) => b.assign(t, Expr::Bin(BinOp::Add, ValTy::I64, l(t), l(c))),
                    None => {
                        let some = b.bin64(BinOp::Ne, l(c), i64c(0));
                        b.if_(l(some), |b| b.ret(vec![i32c(1)]));
                    }
                }
            });
            b.emit(Inst::Br(0));
        });
        failure?;
        match total {
            Some(t) => b.ret(vec![l(t)]),
            None => b.ret(vec![i32c(0)]),
        }
        Ok(b.finish())
    }

    /// `patina.host.part.turn(handle, id, part, len, axis, to, over, ease)`: an entity
    /// op `TurnPart` (`to` in radians, `over` in seconds, made ticks at the world's
    /// rate), submitted as the mod. The op is journaled: a failed run turns nothing.
    #[allow(clippy::too_many_arguments)]
    fn turn_part(
        &self,
        m: &mut Module,
        submit: &(String, String),
        tick_rate: &(String, String),
        op: u32,
        target_entity: u32,
        rotate: u32,
        eases: &[u32],
    ) -> Result<Function, String> {
        let _ = submit;
        let (rate_callee, rate_sig) = self.import(m, &tick_rate.0, &tick_rate.1)?;
        let ease_table = m.data(eases.iter().map(|e| *e as u8).collect::<Vec<u8>>());

        let mut b = FnBuilder::new(
            TURN_PART,
            vec![
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::F64,
                ValTy::F64,
                ValTy::I32,
            ],
            vec![],
        );
        let (handle, name, len, axis, to, over, ease) = (
            b.param(0),
            b.param(2),
            b.param(3),
            b.param(4),
            b.param(5),
            b.param(6),
            b.param(7),
        );
        // The time in ticks at the world's rate, rounded, within a `u16`.
        self.checked(&rate_sig, &[], &b)?;
        let rate = b.call(rate_callee, vec![], &[ValTy::I32])[0];
        let ticks = ticks(
            &mut b,
            l(over),
            l(rate),
            Round::Nearest,
            0,
            i64::from(u16::MAX),
        );

        // `[u32 length][postcard EntityOp::TurnPart]`.
        let room = b.bin32(BinOp::Add, l(len), i32c(64));
        let buf = b.call_fn(runtime::ALLOC, vec![l(room), i32c(4)], &[ValTy::I32])[0];
        let p = b.bin32(BinOp::Add, l(buf), i32c(4));
        let varint = |b: &mut FnBuilder, v: Operand| {
            let next = b.call_fn(codec::VARINT_WRITE, vec![l(p), v], &[ValTy::I32])[0];
            b.assign(p, Expr::Op(l(next)));
        };
        varint(&mut b, i64c(i64::from(op)));
        varint(&mut b, i64c(i64::from(target_entity)));
        varint(&mut b, l(handle));
        let len64 = b.un(UnOp::ExtendU, ValTy::I32, l(len));
        varint(&mut b, l(len64));
        b.emit(Inst::Copy {
            dst: l(p),
            src: l(name),
            len: l(len),
        });
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(len)));
        varint(&mut b, i64c(i64::from(rotate)));
        // The axis in the part's own frame: yaw (0, 1, 0), pitch (1, 0, 0), roll
        // (0, 0, 1), by the prelude's `Axis` cases in order.
        const ONE: i32 = 0x3f80_0000;
        for case in [1, 0, 2] {
            let is = b.bin32(BinOp::Eq, l(axis), i32c(case));
            let bits = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.if_(l(is), |b| b.assign(bits, Expr::Op(i32c(ONE))));
            b.store(MemTy::I32, l(p), 0, l(bits));
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(4)));
        }
        let to32 = b.un(UnOp::F64ToF32Bits, ValTy::F64, l(to));
        b.store(MemTy::I32, l(p), 0, l(to32));
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(4)));
        varint(&mut b, l(ticks));
        let ease_at = b.bin32(BinOp::Add, Operand::Data(ease_table), l(ease));
        let engine_ease = b.load(MemTy::U8, l(ease_at), 0);
        let engine_ease64 = b.un(UnOp::ExtendU, ValTy::I32, l(engine_ease));
        varint(&mut b, l(engine_ease64));
        let total = b.bin32(BinOp::Sub, l(p), l(buf));
        let body = b.bin32(BinOp::Sub, l(total), i32c(4));
        b.store(MemTy::I32, l(buf), 0, l(body));

        // Checked at the call, then submitted as the mod (a refusal the host can
        // foresee fails the run here).
        b.call_fn(crate::glue_ext::SUBMIT_CHECKED, vec![l(buf), l(total)], &[]);
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `patina.host.entity.play_sound(handle, id, key, len)`: a sound event at the
    /// entity, for the players in its range, at normal priority.
    fn play_sound(&self, m: &mut Module, emit: &(String, String)) -> Result<Function, String> {
        let (callee, sig) = self.import(m, &emit.0, &emit.1)?;
        let emission = self.types.param_of(&emit.0, &emit.1, "e")?;
        let ret = self.types.result_of(&emit.0, &emit.1)?;
        let field = |name: &str| -> Result<(wit_parser::Type, Vec<ValTy>), String> {
            let (_, ty) = self.types.field(&emission, name)?;
            let flat = self.types.flat(&ty)?;
            Ok((ty, flat))
        };
        let mut b = FnBuilder::new(
            PLAY_SOUND,
            vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![],
        );
        let (handle, id, key, len) = (b.param(0), b.param(1), b.param(2), b.param(3));
        let mut args = vec![l(key), l(len)];
        let (_, params) = field("params")?;
        args.extend(fill(vec![], &params));
        let (placement, placement_flat) = field("placement")?;
        let on_entity = self.types.case(&placement, "on-entity")?;
        args.extend(fill(
            vec![i32c(on_entity as i32), l(handle), l(id)],
            &placement_flat,
        ));
        let (audience, audience_flat) = field("audience")?;
        let in_range = self.types.case(&audience, "in-range")?;
        args.extend(fill(vec![i32c(in_range as i32)], &audience_flat));
        let (_, range) = field("range")?;
        args.extend(fill(vec![], &range));
        let (_, withhold) = field("withhold-from")?;
        args.extend(fill(vec![], &withhold));
        let (priority, _) = field("priority")?;
        let normal = self.types.case(&priority, "normal")?;
        args.push(i32c(normal as i32));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        args.push(l(rp));
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        // A sound past the tick's budget is dropped by design: not a refusal.
        self.refuse_unless(
            &mut b,
            m,
            &ret,
            rp,
            "the sound was not played",
            &[Self::RATE_LIMITED],
        )?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// Rewrite the host instructions of the module's functions into calls, and add the
    /// functions they call.
    pub fn lower_host(&self, m: &mut Module) -> Result<(), String> {
        let mut needed: BTreeSet<patina_host::BindingId> = BTreeSet::new();
        let mut used = Used::default();
        let mut functions = std::mem::take(&mut m.functions);
        let client = self.client_components.borrow().clone();
        let blocks = self.block_components.borrow().clone();
        for f in &mut functions {
            // Client code is a client component's own: its handlers and functions.
            let of = |names: &[String]| {
                names.iter().any(|c| {
                    f.name
                        .strip_prefix(c.as_str())
                        .is_some_and(|rest| rest.starts_with('.'))
                })
            };
            self.in_client.set(of(&client));
            self.in_block.set(of(&blocks));
            let body = std::mem::take(&mut f.body);
            f.body = self.rewrite(body, m, &mut needed, &mut used, &f.locals)?;
        }
        self.in_client.set(false);
        self.in_block.set(false);
        m.functions = functions;
        let add = |m: &mut Module, f: Function| {
            if m.function(&f.name).is_none() {
                m.functions.push(f);
            }
        };
        // The creature members' glue the mod calls.
        let creature: Vec<(crate::creature::Member, String)> =
            self.creature_fns.borrow().iter().cloned().collect();
        for (member, shape) in creature {
            if member == crate::creature::Member::Face {
                used.submit = true;
            }
            let f = self.creature_fn(m, member, &shape)?;
            add(m, f);
        }
        for binding in needed {
            let f = match &self.resolved.lowerings[&binding] {
                Lowering::Tell {
                    iface,
                    func,
                    styles,
                    to,
                } => self.tell_to(m, iface, func, styles, *to)?,
                Lowering::InventoryHas {
                    containers_of,
                    count,
                    sum,
                } => {
                    let block = self.block_inventory_fns(m, false, false, false, !*sum, *sum)?;
                    used.fail |= !block.is_empty();
                    for f in block {
                        add(m, f);
                    }
                    self.inventory_has(m, containers_of, count, *sum)?
                }
                Lowering::TurnPart {
                    submit,
                    tick_rate,
                    op,
                    target_entity,
                    rotate,
                    eases,
                } => {
                    used.submit = true;
                    self.turn_part(m, submit, tick_rate, *op, *target_entity, *rotate, eases)?
                }
                Lowering::PlaySound { emit } => self.play_sound(m, emit)?,
                Lowering::HasTag { func } => {
                    used.fail = true;
                    self.has_tag(m, func)?
                }
                // A tag's question asks `has_tag`'s glue on the server [tags-and-cues].
                Lowering::TagsContains { has, pred } => {
                    used.fail = true;
                    let f = self.has_tag(m, has)?;
                    add(m, f);
                    self.tags_contains_fn(m, pred)?
                }
                Lowering::TagsSet { func, .. } => {
                    used.fail = true;
                    self.tags_set_fn(m, func)?
                }
                Lowering::Input { value, func } => {
                    used.fail = true;
                    self.input_fn(m, *value, func)?
                }
                Lowering::Stat { id, read } => {
                    used.fail = true;
                    self.stat_fn(m, id, read)?
                }
                Lowering::ZoneArea { read } => {
                    used.fail = true;
                    self.zone_area_fn(m, read)?
                }
                Lowering::Despawn { op, target_entity } => {
                    used.submit = true;
                    self.despawn(*op, *target_entity)
                }
                // Damage given a region is an exact hit [P5; owner-hits]: one
                // function for each form a mod calls.
                Lowering::Gameplay(g) if g.what == crate::bindings::Gameplay::Damage => {
                    used.submit = true;
                    let called = |m: &Module, name: &str| {
                        m.functions.iter().any(|f| crate::calls(&f.body, name))
                    };
                    let exact = called(m, crate::glue_ext::DAMAGE_AT);
                    if exact && called(m, crate::glue_ext::DAMAGE) {
                        let plain = self.gameplay(m, g, false)?;
                        add(m, plain);
                    }
                    self.gameplay(m, g, exact)?
                }
                Lowering::Gameplay(g) => {
                    used.submit = true;
                    self.gameplay(m, g, false)?
                }
                Lowering::NowMs { func } => self.now_ms(m, &func.0, &func.1)?,
                Lowering::StackMint => {
                    used.fail = true;
                    self.stack_mint_fn(m)?
                }
                Lowering::LootRoll => {
                    used.fail = true;
                    self.loot_roll_fn(m)?
                }
                Lowering::ItemTake => {
                    for f in self.block_inventory_fns(m, true, false, false, false, false)? {
                        add(m, f);
                    }
                    self.item_take(m)?
                }
                Lowering::ItemRoom => {
                    for f in self.block_inventory_fns(m, false, true, false, false, false)? {
                        add(m, f);
                    }
                    self.item_room(m)?
                }
                Lowering::ItemGive => {
                    for f in self.block_inventory_fns(m, false, false, true, false, false)? {
                        add(m, f);
                    }
                    self.item_give(m)?
                }
                Lowering::BlockInventory => self.block_inventory_fn(m)?,
                Lowering::InventoryDropAll => {
                    used.fail = true;
                    self.inventory_drop_all_fn(m)?
                }
                Lowering::Position => {
                    used.fail = true;
                    self.position_fn(m)?
                }
                Lowering::WorldPlace => {
                    used.fail = true;
                    self.world_place_fn(m)?
                }
                Lowering::TaskCancel => self.task_cancel(m)?,
                Lowering::TimerRuns => self.timer_runs_fn()?,
                Lowering::TimerStarts => self.timer_starts_fn()?,
                Lowering::PlayerId => crate::world::player_id_fn(),
                Lowering::PlacedPosition
                | Lowering::WorldCarrier
                | Lowering::TeamOf
                | Lowering::TeamsOfKind
                | Lowering::TeamJoin
                | Lowering::TeamLeave
                | Lowering::TeamDisband
                | Lowering::TeamCreate
                | Lowering::PlayerRealm
                | Lowering::EntityPlayers
                | Lowering::WorldPlayers
                | Lowering::PathProgress
                | Lowering::PathPause
                | Lowering::EntityPath
                | Lowering::PathPoints => {
                    used.fail = true;
                    self.world_fn(m, &self.resolved.lowerings[&binding])?
                }
                // One for a `follow` that names a speed, one for a `follow` that
                // names none: a mod has the ones it calls [tier 1].
                Lowering::PathFollow => {
                    used.fail = true;
                    let called = |m: &Module, name: &str| {
                        m.functions.iter().any(|f| crate::calls(&f.body, name))
                    };
                    let at = called(m, crate::world::PATH_FOLLOW_AT);
                    for f in &m.functions {
                        if crate::calls(&f.body, crate::world::PATH_FOLLOW_AT)
                            || crate::calls(&f.body, crate::world::PATH_FOLLOW)
                        {
                        }
                    }
                    if at && called(m, crate::world::PATH_FOLLOW) {
                        let plain = self.path_follow_fn(m, false)?;
                        add(m, plain);
                    }
                    self.path_follow_fn(m, at)?
                }
                // Worlds, realms and the experience [O8; experience-worlds].
                Lowering::Worlds(call) => {
                    used.fail = true;
                    self.worlds_fn(m, *call)?
                }
                // One for a spawn that names its owner, one for a spawn that
                // names none: a mod has the ones it calls.
                Lowering::Spawn => {
                    used.submit = true;
                    let called = |m: &Module, name: &str| {
                        m.functions.iter().any(|f| crate::calls(&f.body, name))
                    };
                    let owned = called(m, crate::world::SPAWN_OWNED);
                    if owned && called(m, crate::world::SPAWN) {
                        let plain = self.spawn_fn(m, false)?;
                        add(m, plain);
                    }
                    self.spawn_fn(m, owned)?
                }
                Lowering::Owner => {
                    used.fail = true;
                    self.owner_fn(m)?
                }
                // Whether an entity's handle is still to come: answered in place.
                Lowering::Pending => continue,
                Lowering::EntityWithin { func } => self.entity_within_fn(m, func)?,
                // A player's body moved, and its speeds [tier 1].
                Lowering::PlayerTeleport => {
                    used.fail = true;
                    self.player_teleport_fn(m)?
                }
                Lowering::PlayerSpeeds(_) => self.player_speeds_fn(m)?,
                Lowering::MovementGravity => self.movement_gravity_fn(m)?,
                Lowering::SetMovementGravity => {
                    used.fail = true;
                    self.set_movement_gravity_fn(m)?
                }
                Lowering::WorldTrace { func } => self.world_trace_fn(m, func)?,
                Lowering::Trace { func } => {
                    for f in
                        self.predicted_host_fns(m, self.pred_global, Some(func), None, None, None)?
                    {
                        add(m, f);
                    }
                    continue;
                }
                Lowering::PlayCue { local, emit } => {
                    for f in self.predicted_host_fns(
                        m,
                        self.pred_global,
                        None,
                        Some((local, emit)),
                        None,
                        None,
                    )? {
                        add(m, f);
                    }
                    continue;
                }
                Lowering::CooldownReady { func } => {
                    for f in
                        self.predicted_host_fns(m, self.pred_global, None, None, Some(func), None)?
                    {
                        add(m, f);
                    }
                    continue;
                }
                Lowering::StartCooldown { func, tick_rate } => {
                    for f in self.predicted_host_fns(
                        m,
                        self.pred_global,
                        None,
                        None,
                        None,
                        Some((func, tick_rate)),
                    )? {
                        add(m, f);
                    }
                    continue;
                }
                Lowering::EntityItemCooldownReady { func } => {
                    for f in self.item_cooldown_fns(m, Some(func), None)? {
                        add(m, f);
                    }
                    continue;
                }
                Lowering::EntityStartItemCooldown { func, tick_rate } => {
                    for f in self.item_cooldown_fns(m, None, Some((func, tick_rate)))? {
                        add(m, f);
                    }
                    continue;
                }
                Lowering::StartMotion {
                    start,
                    released,
                    tick_rate,
                } => {
                    used.fail = true;
                    self.motion_start_fn(m, start, released, tick_rate)?
                }
                Lowering::StopMotion { func } => self.motion_stop_fn(m, func)?,
                Lowering::MakeNoise { func } => self.make_noise_fn(m, func)?,
                Lowering::BlockNear => {
                    used.fail = true;
                    self.near_fn(m)?
                }
                Lowering::PlayerReceive => {
                    used.fail = true;
                    self.receive_fn(m)?
                }
                Lowering::BlockPosition => self.position_of_block_fn(m)?,
                Lowering::ItemCount => self.item_count_fn(m),
                Lowering::ItemKindKey => self.item_kind_fn(m),
                Lowering::ItemSlot => self.item_slot_fn(m),
                Lowering::ItemId => self.item_id_fn(m),
                // The holder's cooldown glue, then the item's over it.
                Lowering::ItemCooldownReady { func } => {
                    for f in
                        self.predicted_host_fns(m, self.pred_global, None, None, Some(func), None)?
                    {
                        add(m, f);
                    }
                    self.item_cooldown_ready_fn(m)
                }
                Lowering::ItemStartCooldown { func, tick_rate } => {
                    for f in self.predicted_host_fns(
                        m,
                        self.pred_global,
                        None,
                        None,
                        None,
                        Some((func, tick_rate)),
                    )? {
                        add(m, f);
                    }
                    self.item_start_cooldown_fn(m)
                }
                Lowering::ItemName => self.item_name_fn(m)?,
                Lowering::BlockAt => {
                    used.fail = true;
                    self.block_at_fn(m)?
                }
                Lowering::AreaScan(find) => {
                    used.fail = true;
                    self.area_scan_fn(m, *find)?
                }
                Lowering::Perm(p) => {
                    used.fail = true;
                    self.perm_fn(m, *p)?
                }
                Lowering::IsEmpty => {
                    used.fail = true;
                    self.is_empty_fn(m)?
                }
                Lowering::SetBlock => {
                    used.fail = true;
                    self.set_block_fn(m)?
                }
                Lowering::CanEdit => self.can_edit_fn(m)?,
                Lowering::BreakBlock => {
                    used.fail = true;
                    self.break_block_fn(m)?
                }
                Lowering::WorldDrop => {
                    used.fail = true;
                    self.world_drop_fn(m)?
                }
                Lowering::BlockAs => {
                    used.fail = true;
                    self.block_as_fn(m)?
                }
                Lowering::IsNight => self.is_night_fn(m)?,
                Lowering::ClockNow => self.clock_now_fn(m)?,
                Lowering::ClockDay => self.day_fn(m, false)?,
                Lowering::ClockDayLength => self.day_fn(m, true)?,
                Lowering::ClockSet => {
                    used.fail = true;
                    self.clock_set_fn(m)?
                }
                Lowering::Protect(un) => {
                    used.fail = true;
                    self.protect_fn(m, *un)?
                }
                _ => continue,
            };
            add(m, f);
        }
        // A block's properties: each one's slot, found once for each block type,
        // and a read or a write of it where the code has one [B2].
        let props = std::mem::take(&mut used.props);
        if !props.is_empty() {
            used.fail = true;
        }
        let slots: BTreeSet<(&str, bool)> =
            props.iter().map(|(n, b, _)| (n.as_str(), *b)).collect();
        for (name, boolean) in slots {
            let f = self.prop_slot_fn(m, name, boolean)?;
            add(m, f);
        }
        for (name, boolean, write) in &props {
            let f = if *write {
                self.prop_set_fn(m, name, *boolean)?
            } else {
                self.prop_get_fn(m, name, *boolean)?
            };
            add(m, f);
        }
        // A block read as a type: each of its properties read, through the type's
        // slot, found once [B6; blocks-1].
        let props_of = std::mem::take(&mut used.props_of);
        if !props_of.is_empty() {
            used.fail = true;
        }
        for (key, name, boolean) in &props_of {
            for f in self.prop_of_fns(m, key, name, *boolean)? {
                add(m, f);
            }
        }
        if used.amounts {
            used.fail = true;
            for f in self.amount_fns(m)? {
                add(m, f);
            }
        }
        if used.cells {
            let f = self.amount_put_at(m)?;
            add(m, f);
        }
        if used.block_cells {
            for f in self.block_amount_fns(m, used.cells)? {
                add(m, f);
            }
        }
        if used.random {
            let f = self.random_fn(m)?;
            add(m, f);
        }
        if used.emit {
            used.fail = true;
            let f = self.emit(m)?;
            add(m, f);
        }
        if used.runs {
            for f in self.runs(m)? {
                add(m, f);
            }
        }
        if used.submit {
            used.fail = true;
            let f = self.submit_checked(m)?;
            add(m, f);
        }
        if used.fail {
            let f = self.fail_here(m)?;
            add(m, f);
        }
        if used.fault {
            let f = self.fault(m)?;
            add(m, f);
        }
        Ok(())
    }

    /// The registry key of the mod's amount type `#i`: `<mod>:<amount_in_snake>`,
    /// a dependency's under that mod's id [X4].
    pub(crate) fn amount_key(&self, kind: &str) -> Result<String, String> {
        let i: usize = kind
            .strip_prefix('#')
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| format!("amount `{kind}` is not one of the mod's"))?;
        let name = self
            .amounts
            .get(i)
            .ok_or_else(|| format!("the mod has no amount #{i}"))?;
        let owner =
            self.amount_owners
                .iter()
                .find(|(at, _)| *at == i)
                .map_or(self.key_ns, |(_, m)| {
                    self.key_namespaces
                        .get(m)
                        .map_or(m.as_str(), String::as_str)
                });
        Ok(format!("{owner}:{}", crate::decls::snake(name)))
    }

    /// Host instructions to calls: bindings to their glue, faults to `failing` then a
    /// trap.
    ///
    /// Generated code nests about three instructions a source level (about 770
    /// deep at the parser's limit), so the walk keeps its place in a stack of its
    /// own, not the thread's: how deep code nests costs no stack here. Every
    /// instruction that holds no others is rewritten by [`Self::rewrite_flat`].
    /// `locals` are the function's locals' types.
    fn rewrite(
        &self,
        body: Vec<Inst>,
        m: &mut Module,
        needed: &mut BTreeSet<patina_host::BindingId>,
        used: &mut Used,
        locals: &[ValTy],
    ) -> Result<Vec<Inst>, String> {
        /// What the instructions being rewritten become when they are done.
        enum Wrap {
            /// The whole body.
            Root,
            Block,
            Loop,
            /// An `if`'s first branch: its second is still to do.
            Then {
                cond: Operand,
                otherwise: Vec<Inst>,
            },
            /// An `if`'s second branch.
            Else {
                cond: Operand,
                then: Vec<Inst>,
            },
        }
        struct Level {
            rest: std::vec::IntoIter<Inst>,
            out: Vec<Inst>,
            wrap: Wrap,
        }
        let level = |body: Vec<Inst>, wrap: Wrap| Level {
            out: Vec::with_capacity(body.len()),
            rest: body.into_iter(),
            wrap,
        };
        let mut stack = vec![level(body, Wrap::Root)];
        loop {
            let top = stack.last_mut().expect("the root is popped only to return");
            match top.rest.next() {
                Some(Inst::Block(b)) => stack.push(level(b, Wrap::Block)),
                Some(Inst::Loop(b)) => stack.push(level(b, Wrap::Loop)),
                Some(Inst::If {
                    cond,
                    then,
                    otherwise,
                }) => stack.push(level(then, Wrap::Then { cond, otherwise })),
                Some(other) => self.rewrite_flat(other, &mut top.out, m, needed, used, locals)?,
                None => {
                    let done = stack.pop().expect("it was the top");
                    let inst = match done.wrap {
                        Wrap::Root => return Ok(done.out),
                        Wrap::Block => Inst::Block(done.out),
                        Wrap::Loop => Inst::Loop(done.out),
                        Wrap::Then { cond, otherwise } => {
                            stack.push(level(
                                otherwise,
                                Wrap::Else {
                                    cond,
                                    then: done.out,
                                },
                            ));
                            continue;
                        }
                        Wrap::Else { cond, then } => Inst::If {
                            cond,
                            then,
                            otherwise: done.out,
                        },
                    };
                    stack
                        .last_mut()
                        .expect("only the root has no parent")
                        .out
                        .push(inst);
                }
            }
        }
    }

    /// One instruction that holds no others, rewritten onto `out`.
    #[inline(never)]
    fn rewrite_flat(
        &self,
        i: Inst,
        out: &mut Vec<Inst>,
        m: &mut Module,
        needed: &mut BTreeSet<patina_host::BindingId>,
        used: &mut Used,
        locals: &[ValTy],
    ) -> Result<(), String> {
        {
            match i {
                Inst::HostCall {
                    binding,
                    args,
                    results,
                } => {
                    let lowering = self
                        .resolved
                        .lowerings
                        .get(&binding)
                        .ok_or_else(|| format!("binding {} has no lowering", binding.0))?;
                    let call = |name: &str, args: Vec<Operand>, results: Vec<Local>| Inst::Call {
                        callee: Callee::Func(name.into()),
                        args,
                        results,
                    };
                    let copy = |out: &mut Vec<Inst>, from: &[Operand], results: &[Local]| {
                        for (r, a) in results.iter().zip(from) {
                            out.push(Inst::Set(*r, Expr::Op(a.clone())));
                        }
                    };
                    match lowering {
                        // A creature's member [H6]: a memory's glue is one per
                        // shape of value, which the call's values say.
                        Lowering::Creature(member) => {
                            use crate::creature::{Member, shape_of};
                            let ty_of = |o: &Operand| match o {
                                Operand::Local(x) => locals[x.0 as usize],
                                Operand::I64(_) => ValTy::I64,
                                Operand::F64(_) => ValTy::F64,
                                Operand::F32(_) => ValTy::F32,
                                _ => ValTy::I32,
                            };
                            // A tick and a list of entities are as the kind
                            // declares them, whose key is written out [creatures-1].
                            let declared = match (member, args.get(2)) {
                                (Member::Recall | Member::Remember, Some(Operand::Data(d))) => m
                                    .data
                                    .get(d.0 as usize)
                                    .and_then(|k| std::str::from_utf8(k).ok())
                                    .and_then(|k| self.memory_types.get(k))
                                    .and_then(crate::creature::declared_shape),
                                _ => None,
                            };
                            let shape = match (member, declared) {
                                (_, Some(shape)) => shape,
                                (Member::Recall, None) => {
                                    let tys: Vec<ValTy> =
                                        results[1..].iter().map(|r| locals[r.0 as usize]).collect();
                                    shape_of(&tys).to_string()
                                }
                                (Member::Remember, None) => {
                                    let tys: Vec<ValTy> =
                                        args[4..args.len() - 2].iter().map(ty_of).collect();
                                    shape_of(&tys).to_string()
                                }
                                _ => String::new(),
                            };
                            self.creature_fns
                                .borrow_mut()
                                .insert((*member, shape.to_string()));
                            out.push(call(&member.name(&shape), args, results));
                        }
                        // A player: peer, durable id, body; then the text, the
                        // style and `for:`. The world is nothing, a team its id
                        // [M7].
                        Lowering::Tell { to, .. } => {
                            needed.insert(binding);
                            let a = match to {
                                crate::tasks::TellTo::Player => {
                                    let mut a = args[0..3].to_vec();
                                    a.extend_from_slice(&args[5..]);
                                    a
                                }
                                _ => args.clone(),
                            };
                            out.push(call(to.glue(), a, results));
                        }
                        Lowering::Inventory => copy(out, &args[3..5], &results),
                        // A block's own container [B3].
                        Lowering::BlockInventory => {
                            needed.insert(binding);
                            self.block_inventory.set(true);
                            out.push(call(
                                crate::block_inventory::BLOCK_INVENTORY,
                                Vec::new(),
                                results,
                            ));
                        }
                        Lowering::InventoryDropAll => {
                            needed.insert(binding);
                            used.fail = true;
                            out.push(call(
                                crate::block_inventory::INVENTORY_DROP_ALL,
                                args,
                                results,
                            ));
                        }
                        Lowering::Model | Lowering::Part => copy(out, &args, &results),
                        Lowering::InventoryHas { sum, .. } => {
                            needed.insert(binding);
                            let name = if *sum { INVENTORY_COUNT } else { INVENTORY_HAS };
                            out.push(call(name, args, results));
                        }
                        Lowering::TurnPart { .. } => {
                            needed.insert(binding);
                            // The part: entity, id, name; then axis, to, over, ease.
                            let mut a = vec![args[0].clone(), args[1].clone()];
                            a.extend_from_slice(&args[2..]);
                            out.push(call(TURN_PART, a, results));
                        }
                        Lowering::PlaySound { .. } => {
                            needed.insert(binding);
                            out.push(call(PLAY_SOUND, args, results));
                        }
                        Lowering::HasTag { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::glue_ext::HAS_TAG, args, results));
                        }
                        // The tags (the entity: its handle and id), then the tag's
                        // key [P3; tags-and-cues].
                        Lowering::TagsContains { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::glue_ext::TAGS_CONTAINS, args, results));
                        }
                        Lowering::TagsSet { on, .. } => {
                            needed.insert(binding);
                            let mut a = args;
                            a.push(Operand::I32(i32::from(*on)));
                            out.push(call(crate::glue_ext::TAGS_SET, a, results));
                        }
                        // The input: the entity, then the action's key. Client code
                        // reads this machine's own; the rest, the body's played
                        // input [P1, D5; client-team].
                        Lowering::Input { value, .. } if self.in_client.get() => {
                            let name = match value {
                                true => crate::client::INPUT_VALUE,
                                false => crate::client::INPUT_HELD,
                            };
                            out.push(call(name, args, results));
                        }
                        Lowering::Input { value, .. } => {
                            needed.insert(binding);
                            let name = match value {
                                true => crate::glue_ext::INPUT_VALUE,
                                false => crate::glue_ext::INPUT_HELD,
                            };
                            out.push(call(name, args, results));
                        }
                        Lowering::Despawn { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::glue_ext::DESPAWN, args, results));
                        }
                        // The entity, then the stat's key [reach: bulk-14's E10].
                        Lowering::Stat { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::glue_ext::STAT, args, results));
                        }
                        // The entity's handle and id [B6; text-areas].
                        Lowering::ZoneArea { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::zones::ZONE_AREA, args, results));
                        }
                        // Damage given a region (its flag not a written `none`)
                        // is an exact hit; without one, the area damage it always
                        // was, byte for byte [P5; owner-hits].
                        Lowering::Gameplay(g)
                            if g.what == crate::bindings::Gameplay::Damage
                                && matches!(args.get(8), Some(flag) if *flag != Operand::I32(0)) =>
                        {
                            needed.insert(binding);
                            out.push(call(crate::glue_ext::DAMAGE_AT, args, results));
                        }
                        Lowering::Gameplay(g) if g.what == crate::bindings::Gameplay::Damage => {
                            needed.insert(binding);
                            out.push(call(
                                crate::glue_ext::DAMAGE,
                                args[..8.min(args.len())].to_vec(),
                                results,
                            ));
                        }
                        Lowering::Gameplay(g) => {
                            needed.insert(binding);
                            let name = match g.what {
                                crate::bindings::Gameplay::Damage => crate::glue_ext::DAMAGE,
                                crate::bindings::Gameplay::Heal => crate::glue_ext::HEAL,
                                crate::bindings::Gameplay::Effect => crate::glue_ext::APPLY_EFFECT,
                                crate::bindings::Gameplay::RemoveEffect => {
                                    crate::glue_ext::REMOVE_EFFECT
                                }
                            };
                            out.push(call(name, args, results));
                        }
                        // `world` and `realm` are handed the run's entity: whose
                        // world they are, kept for `run_space` [O8; reach]. Client
                        // code's world is this machine's.
                        // (Of the unit bindings, only these are handed anything.)
                        Lowering::Unit
                            if !self.in_client.get()
                                && !self.in_block.get()
                                && !args.is_empty() =>
                        {
                            self.here_global(m);
                            out.push(call(crate::blocks::HERE_SET, vec![args[0].clone()], vec![]));
                        }
                        Lowering::Unit => {}
                        // In client code: this machine's carriers [D3].
                        Lowering::WorldCarrier if self.in_client.get() => {
                            out.push(call(
                                crate::client::CARRIER,
                                vec![Operand::I32(crate::client::SCOPE_WORLD)],
                                results,
                            ));
                        }
                        Lowering::Worlds(
                            c @ (crate::worlds::WorldsCall::RealmCarrier
                            | crate::worlds::WorldsCall::ExperienceCarrier),
                        ) if self.in_client.get() => {
                            let scope = if *c == crate::worlds::WorldsCall::RealmCarrier {
                                crate::client::SCOPE_REALM
                            } else {
                                crate::client::SCOPE_EXPERIENCE
                            };
                            out.push(call(
                                crate::client::CARRIER,
                                vec![Operand::I32(scope)],
                                results,
                            ));
                        }
                        // In client code: where it is drawn this frame [D2].
                        Lowering::Position if self.in_client.get() => {
                            out.push(call(crate::client::DRAWN, vec![args[0].clone()], results));
                        }
                        // The entity's handle, then the place's three axes.
                        Lowering::WorldPlace => {
                            needed.insert(binding);
                            let mut with = vec![args[0].clone()];
                            with.extend(args.iter().skip(2).cloned());
                            out.push(call(crate::calling::WORLD_PLACE, with, results));
                        }
                        // An entity is its handle and its lasting id.
                        Lowering::Position => {
                            needed.insert(binding);
                            out.push(call(
                                crate::calling::POSITION,
                                vec![args[0].clone()],
                                results,
                            ));
                        }
                        Lowering::TaskCancel => {
                            needed.insert(binding);
                            out.push(call(crate::tasks::TASK_CANCEL, args, results));
                        }
                        // A timer's interval, and whether its code runs: the
                        // entity (its handle and lasting id) is the timer
                        // system's to know.
                        Lowering::TimerRuns => {
                            needed.insert(binding);
                            out.push(call(
                                crate::timers::RUNS,
                                args[2.min(args.len())..].to_vec(),
                                results,
                            ));
                        }
                        Lowering::TimerStarts => {
                            needed.insert(binding);
                            out.push(call(crate::timers::STARTS, Vec::new(), results));
                        }
                        // An entity spawned in this run has its lasting id and no
                        // handle yet.
                        Lowering::Pending => {
                            if let (Some(r), Some(handle)) = (results.first(), args.first()) {
                                out.push(Inst::Set(
                                    *r,
                                    Expr::Bin(
                                        patina_ir::BinOp::Eq,
                                        patina_ir::ValTy::I64,
                                        handle.clone(),
                                        Operand::I64(0),
                                    ),
                                ));
                            }
                        }
                        // Who an entity belongs to: its row's owner, when that
                        // is a player.
                        Lowering::Owner => {
                            needed.insert(binding);
                            out.push(call(
                                crate::calling::OWNER,
                                args[..1.min(args.len())].to_vec(),
                                results,
                            ));
                        }
                        // A spawn with no owner written (the last six values are
                        // an owner that is not there) is the plain spawn, and a
                        // mod that never names an owner has no code for one.
                        // With `with:`, after the owner: how many components, each
                        // one's index and the mask of its vars given, then their
                        // values [TIER-2 D6; reach; the owner's decision 7].
                        Lowering::Spawn if matches!(args.get(11), Some(Operand::I64(_))) => {
                            needed.insert(binding);
                            let Some(Operand::I64(n)) = args.get(11) else {
                                unreachable!("matched above")
                            };
                            let n = usize::try_from(*n).unwrap_or(0);
                            let groups: Vec<(i64, i64)> = (0..n)
                                .filter_map(|k| {
                                    match (args.get(12 + 2 * k), args.get(13 + 2 * k)) {
                                        (Some(Operand::I64(ci)), Some(Operand::I64(mask))) => {
                                            Some((*ci, *mask))
                                        }
                                        _ => None,
                                    }
                                })
                                .collect();
                            let name = crate::world::spawn_with_name(&groups);
                            let mut with = args[..11].to_vec();
                            with.extend_from_slice(&args[(12 + 2 * n).min(args.len())..]);
                            out.push(call(&name, with, results));
                        }
                        Lowering::Spawn => {
                            needed.insert(binding);
                            let owner =
                                matches!(args.get(5), Some(flag) if *flag != Operand::I32(0));
                            out.push(if owner {
                                call(crate::world::SPAWN_OWNED, args, results)
                            } else {
                                call(
                                    crate::world::SPAWN,
                                    args[..5.min(args.len())].to_vec(),
                                    results,
                                )
                            });
                        }
                        Lowering::PlacedPosition
                        | Lowering::WorldCarrier
                        | Lowering::TeamOf
                        | Lowering::TeamsOfKind
                        | Lowering::TeamJoin
                        | Lowering::TeamLeave
                        | Lowering::TeamDisband
                        | Lowering::TeamCreate
                        | Lowering::PlayerRealm
                        | Lowering::EntityPlayers
                        | Lowering::WorldPlayers
                        | Lowering::PathProgress
                        | Lowering::PathPause
                        | Lowering::EntityPath
                        | Lowering::PathPoints => {
                            needed.insert(binding);
                            out.push(call(crate::world::name_of(lowering), args, results));
                        }
                        // A `follow` with no speed written (the last two values are
                        // a speed that is not there) is the plain follow, and a mod
                        // that never names a speed has no code for one [tier 1].
                        Lowering::PathFollow => {
                            needed.insert(binding);
                            let at = matches!(args.get(3), Some(flag) if *flag != Operand::I32(0));
                            out.push(if at {
                                call(crate::world::PATH_FOLLOW_AT, args, results)
                            } else {
                                call(
                                    crate::world::PATH_FOLLOW,
                                    args[..3.min(args.len())].to_vec(),
                                    results,
                                )
                            });
                        }
                        Lowering::Worlds(c) => {
                            needed.insert(binding);
                            out.push(call(c.glue(), args, results));
                        }
                        // A player is their peer, id and body: the id's halves.
                        Lowering::PlayerId => {
                            needed.insert(binding);
                            out.push(call(
                                crate::world::PLAYER_ID,
                                args.get(1..3).unwrap_or_default().to_vec(),
                                results,
                            ));
                        }
                        // The press's aim is the predicted run's: nothing to carry.
                        Lowering::Aim => {}
                        // A player (peer, id, body), then the place and the look
                        // [tier 1].
                        Lowering::PlayerTeleport => {
                            needed.insert(binding);
                            out.push(call(crate::body::PLAYER_TELEPORT, args, results));
                        }
                        // The player's connection, and which speed.
                        Lowering::PlayerSpeeds(k) => {
                            needed.insert(binding);
                            out.push(call(
                                crate::body::PLAYER_SPEEDS,
                                vec![args[0].clone(), Operand::I32(i32::from(*k))],
                                results,
                            ));
                        }
                        // The body, and for a set the value [P4].
                        Lowering::MovementGravity => {
                            needed.insert(binding);
                            out.push(call(crate::body::MOVEMENT_GRAVITY, args, results));
                        }
                        Lowering::SetMovementGravity => {
                            needed.insert(binding);
                            out.push(call(crate::body::SET_MOVEMENT_GRAVITY, args, results));
                        }
                        // A player: peer, durable id, body; then the range.
                        Lowering::EntityWithin { .. } => {
                            needed.insert(binding);
                            out.push(call(
                                crate::predicted::ENTITY_WITHIN,
                                vec![args[0].clone(), args[5].clone()],
                                results,
                            ));
                        }
                        Lowering::Trace { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::predicted::TRACE, args, results));
                        }
                        // A screen: on the server, or this machine's in client code
                        // [C5, P6; items-screens-1].
                        Lowering::Screen(c) => {
                            out.push(call(c.glue(self.in_client.get()), args, results));
                        }
                        // The two ends, then what it may hit [P5; items-screens-1].
                        Lowering::WorldTrace { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::predicted::WORLD_TRACE, args, results));
                        }
                        // A hit is its point, its distance and its `Entity?`.
                        Lowering::NowMs { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::tasks::NOW_MS, vec![], results));
                        }
                        // A player is their peer, id and body: a connection is a
                        // peer that is not 0.
                        Lowering::PlayerOnline => {
                            if let (Some(r), Some(peer)) = (results.first(), args.first()) {
                                out.push(Inst::Set(
                                    *r,
                                    Expr::Bin(
                                        patina_ir::BinOp::Ne,
                                        patina_ir::ValTy::I64,
                                        peer.clone(),
                                        Operand::I64(0),
                                    ),
                                ));
                            }
                        }
                        // A stack is its held value, its kind's key and its count.
                        Lowering::ItemTake | Lowering::ItemRoom | Lowering::ItemGive => {
                            needed.insert(binding);
                            used.fail = true;
                            let name = match lowering {
                                Lowering::ItemTake => crate::items::ITEM_TAKE,
                                Lowering::ItemRoom => crate::items::ITEM_ROOM,
                                _ => crate::items::ITEM_GIVE,
                            };
                            out.push(call(name, args, results));
                        }
                        Lowering::StackKind => copy(out, &args[1..3], &results),
                        Lowering::StackCount => copy(out, &args[3..4], &results),
                        // A kind's name in each reader's language: the engine's
                        // verbatim message of its key as an item [C11; screens-text-1].
                        Lowering::ItemName => {
                            needed.insert(binding);
                            out.push(call(crate::items::ITEM_NAME, args[0..2].to_vec(), results));
                        }
                        Lowering::HitPoint => copy(out, &args[0..3], &results),
                        Lowering::HitDistance => copy(out, &args[3..4], &results),
                        Lowering::HitEntity => copy(out, &args[4..7], &results),
                        // Then the way the surface faces and the block's cell [P5].
                        Lowering::HitNormal => copy(out, &args[7..10], &results),
                        Lowering::HitBlock => copy(out, &args[10..14], &results),
                        Lowering::HitRegion => copy(out, &args[14..17], &results),
                        // In client code, a sound on this machine only
                        // [items-screens-1].
                        Lowering::PlayCue { .. } if self.in_client.get() => {
                            out.push(call(crate::client::CUE, args, results));
                        }
                        Lowering::PlayCue { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::predicted::PLAY_CUE, args, results));
                        }
                        Lowering::CooldownReady { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::predicted::COOLDOWN_READY, args, results));
                        }
                        Lowering::StartCooldown { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::predicted::START_COOLDOWN, args, results));
                        }
                        Lowering::EntityItemCooldownReady { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::predicted::ITEM_COOLDOWN_READY, args, results));
                        }
                        Lowering::EntityStartItemCooldown { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::predicted::START_ITEM_COOLDOWN, args, results));
                        }
                        Lowering::StartMotion { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::motion::MOTION_START, args, results));
                        }
                        Lowering::StopMotion { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::motion::MOTION_STOP, args, results));
                        }
                        Lowering::MakeNoise { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::motion::MAKE_NOISE, args, results));
                        }
                        Lowering::Missing => {
                            return Err(format!(
                                "binding {} has no host target and was not lowered as a fault",
                                binding.0
                            ));
                        }
                        // Lowered in a brush's code before the host's; the checker
                        // keeps them out of other code (P0949).
                        Lowering::Editor(member) => {
                            return Err(format!(
                                "the editor's `{member:?}` is called outside a brush's code"
                            ));
                        }
                        // Client code's own members [P6; rung 14]: the frame being
                        // drawn is nothing; a shape goes in the frame's buffer; a
                        // socket is asked of the pose drawn this frame (the
                        // entity's handle and the key; its lasting id is not used).
                        Lowering::Client(member) => {
                            use crate::bindings::ClientMember as C;
                            needed.insert(binding);
                            match member {
                                C::Draw | C::Camera | C::Requests | C::Pointer | C::Crosshair => {}
                                // Each of the crosshair's members reads the frame's
                                // cursor target [reach].
                                C::CrosshairBlock | C::CrosshairPlace => {
                                    let name = crate::client::crosshair_fn_name(*member)
                                        .expect("a crosshair member");
                                    out.push(call(name, vec![], results));
                                }
                                // The request, `Component.name`, then its values and
                                // the entity's handle and id.
                                C::Request => {
                                    let Some(Operand::Data(d)) = args.first() else {
                                        return Err("`requests.send` names no request".into());
                                    };
                                    let named = m
                                        .data
                                        .get(d.0 as usize)
                                        .and_then(|b| String::from_utf8(b.clone()).ok())
                                        .ok_or("`requests.send`'s request is not text")?;
                                    out.push(call(
                                        &format!("{}{named}", crate::requests::SEND),
                                        args[2..].to_vec(),
                                        results,
                                    ));
                                }
                                C::Rope | C::Line | C::Ring | C::Text => {
                                    let (name, args) = self.draw_call(m, *member, args)?;
                                    out.push(call(&name, args, results));
                                }
                                // A box's place and size, then its style [tier 1].
                                C::Box => out.push(call(crate::client::BOX, args, results)),
                                // Three lines, the marker's own encoder [tier 1].
                                C::Marker => out.push(call(crate::client::MARKER, args, results)),
                                C::Me => out.push(call(crate::client::ME, args, results)),
                                // The camera is nothing (above); each of its members
                                // reads the frame's camera [P6; reach-1].
                                C::CameraPosition
                                | C::CameraForward
                                | C::CameraUp
                                | C::CameraFov
                                | C::CameraMode => {
                                    let name = crate::client::camera_fn_name(*member)
                                        .expect("a camera member");
                                    out.push(call(name, vec![], results));
                                }
                                // So is the pointer, and each of its members reads
                                // the tick's pointer; `on_ground` is given its height
                                // [P6; tier 1].
                                C::PointerFree
                                | C::PointerOverView
                                | C::PointerOrigin
                                | C::PointerDirection
                                | C::PointerOnGround
                                | C::PointerBlock
                                | C::PointerFace => {
                                    let name = crate::client::pointer_fn_name(*member)
                                        .expect("a pointer member");
                                    out.push(call(name, args, results));
                                }
                                C::Shake => out.push(call(crate::client::SHAKE, args, results)),
                                // The context's key, after the input's entity; a push
                                // is handed its site and the run's entity too
                                // [tier 1].
                                C::InputEnter | C::InputLeave | C::InputActive => {
                                    let (name, n) = match member {
                                        C::InputEnter => (crate::client::INPUT_ENTER, 4),
                                        C::InputLeave => (crate::client::INPUT_LEAVE, 2),
                                        _ => (crate::client::INPUT_ACTIVE, 2),
                                    };
                                    let a = args[args.len() - n..].to_vec();
                                    out.push(call(name, a, results));
                                }
                                // A ray: the camera's from its eye, the pointer's
                                // along its ray; each call's values [tier 1].
                                C::CameraTrace => {
                                    out.push(call(crate::client::CAMERA_TRACE, args, results));
                                }
                                C::PointerEntity => {
                                    out.push(call(crate::client::POINTER_ENTITY, args, results));
                                }
                                // The camera moved: each call's values, then its site
                                // and the run's entity [tier 1].
                                C::CameraSetMode | C::CameraMoveTo | C::CameraFlySpeed => {
                                    let (name, n) = match member {
                                        C::CameraSetMode => (crate::client::CAMERA_SET_MODE, 3),
                                        C::CameraMoveTo => (crate::client::CAMERA_MOVE_TO, 12),
                                        _ => (crate::client::CAMERA_FLY_SPEED, 3),
                                    };
                                    let a = args[args.len() - n..].to_vec();
                                    out.push(call(name, a, results));
                                }
                                // What the player would use: read alone, the player
                                // not passed [tier 1].
                                C::WouldUse => {
                                    out.push(call(crate::client::WOULD_USE, vec![], results));
                                }
                                // The player's device, likewise [tier 1].
                                C::Device => out.push(call(crate::client::DEVICE, vec![], results)),
                                C::Gamepad => {
                                    out.push(call(crate::client::GAMEPAD, vec![], results))
                                }
                                // The player, its text and the level [TIER-2 A3].
                                C::Notify => out.push(call(crate::client::NOTIFY, args, results)),
                                // The strengths and the time, after the player.
                                C::Rumble => {
                                    let a = args[args.len() - 3..].to_vec();
                                    out.push(call(crate::client::RUMBLE, a, results));
                                }
                                C::Particles => {
                                    out.push(call(crate::client::PARTICLES, args, results))
                                }
                                // The cue's id [tags-and-cues].
                                C::StopCue => {
                                    out.push(call(crate::client::STOP_CUE, args, results))
                                }
                                C::Socket => {
                                    let a: Vec<Operand> = args
                                        .iter()
                                        .enumerate()
                                        .filter(|(k, _)| *k != 1)
                                        .map(|(_, a)| a.clone())
                                        .collect();
                                    out.push(call(crate::client::SOCKET, a, results));
                                }
                            }
                        }
                        Lowering::Lowered => {
                            return Err(format!(
                                "binding {} is worked out by the compiled code and should not reach the backend",
                                binding.0
                            ));
                        }
                        // New items from the experience [B7].
                        Lowering::StackMint => {
                            needed.insert(binding);
                            out.push(call(crate::world::STACK_MINT, args, results));
                        }
                        // A loot table's stacks, held [B7; blocks-1 E2]: the table's
                        // key, then the call's place (the checker's).
                        Lowering::LootRoll => {
                            needed.insert(binding);
                            out.push(call(crate::world::LOOT_ROLL, args, results));
                        }
                        // A stack ended on purpose: the amount's own burn, of the
                        // held value, with its reason (the stack's kind and count
                        // go with it).
                        Lowering::StackBurn => {
                            used.amounts = true;
                            let a = vec![args[0].clone(), args[4].clone(), args[5].clone()];
                            out.push(call(crate::glue_ext::AMOUNT_BURN, a, results));
                        }
                        // `block.near(kind, within:)`: the block is no value (its
                        // cell is the run's); the kind's key, then how far.
                        Lowering::BlockNear => {
                            needed.insert(binding);
                            out.push(call(crate::blocks::NEAR, args, results));
                        }
                        // The world's day: no receiver (the clock is nothing); `set`
                        // takes the time of day [TIER-2 A5].
                        Lowering::ClockDay | Lowering::ClockDayLength | Lowering::ClockSet => {
                            needed.insert(binding);
                            let name = match lowering {
                                Lowering::ClockDay => crate::day::CLOCK_DAY,
                                Lowering::ClockDayLength => crate::day::CLOCK_DAY_LENGTH,
                                _ => crate::day::CLOCK_SET,
                            };
                            out.push(call(name, args, results));
                        }
                        // An area protected or not: its values, then the node and
                        // the reason [TIER-2 A7].
                        Lowering::Protect(un) => {
                            needed.insert(binding);
                            let name = if *un {
                                crate::protect::UNPROTECT
                            } else {
                                crate::protect::PROTECT
                            };
                            out.push(call(name, args, results));
                        }
                        // `analytics` is nothing; an event, the checker's string
                        // (name and keys), then its values: the glue made for that
                        // string [TIER-2 A4].
                        Lowering::Analytics(false) => {}
                        Lowering::Analytics(true) => {
                            let Some(Operand::Data(d)) = args.first() else {
                                return Err("`analytics.emit` carries no event".into());
                            };
                            let desc = m
                                .data
                                .get(d.0 as usize)
                                .and_then(|b| String::from_utf8(b.clone()).ok())
                                .ok_or("`analytics.emit`'s event is not text")?;
                            out.push(call(
                                &format!("{}{desc}", crate::analytics::EMIT),
                                args[2..].to_vec(),
                                results,
                            ));
                        }
                        // The player's five values, then the node's or the limit's
                        // name; client code asks for its own player [TIER-2 A2].
                        Lowering::Perm(p) if self.in_client.get() => {
                            out.push(call(p.client_glue(), args, results));
                        }
                        Lowering::Perm(p) => {
                            needed.insert(binding);
                            out.push(call(p.glue(), args, results));
                        }
                        // The kind's key, the area's flat values, then (a find)
                        // how many at most: `world` carries none [TIER-2 A1].
                        Lowering::AreaScan(find) => {
                            needed.insert(binding);
                            let name = if *find {
                                crate::blocks::AREA_FIND
                            } else {
                                crate::blocks::AREA_COUNT
                            };
                            out.push(call(name, args, results));
                        }
                        // The player's five values, then the stack's four.
                        Lowering::PlayerReceive => {
                            needed.insert(binding);
                            out.push(call(crate::blocks::RECEIVE, args, results));
                        }
                        // The stack's four, then the place (`world` carries none).
                        Lowering::WorldDrop => {
                            needed.insert(binding);
                            out.push(call(crate::blocks::WORLD_DROP, args, results));
                        }
                        // The run's block, and the world it is in: `block` and
                        // `world` carry no values, so the arguments are the place
                        // (and the type), each to its glue [B6, A8].
                        // The run's stack [items-1]: `item` carries no value.
                        Lowering::ItemCount
                        | Lowering::ItemKindKey
                        | Lowering::ItemSlot
                        | Lowering::ItemId
                        | Lowering::ItemCooldownReady { .. }
                        | Lowering::ItemStartCooldown { .. } => {
                            needed.insert(binding);
                            let name = match lowering {
                                Lowering::ItemCount => crate::item_kinds::ITEM_COUNT,
                                Lowering::ItemId => crate::item_kinds::ITEM_ID,
                                Lowering::ItemKindKey => crate::item_kinds::ITEM_KIND,
                                Lowering::ItemCooldownReady { .. } => {
                                    crate::item_kinds::ITEM_COOLDOWN_READY
                                }
                                Lowering::ItemStartCooldown { .. } => {
                                    crate::item_kinds::ITEM_START_COOLDOWN
                                }
                                _ => crate::item_kinds::ITEM_SLOT,
                            };
                            out.push(call(name, args, results));
                        }
                        Lowering::BlockPosition
                        | Lowering::BlockAt
                        | Lowering::IsEmpty
                        | Lowering::SetBlock
                        | Lowering::CanEdit
                        | Lowering::BreakBlock
                        | Lowering::BlockAs
                        | Lowering::IsNight
                        | Lowering::ClockNow => {
                            needed.insert(binding);
                            let name = match lowering {
                                Lowering::BlockPosition => crate::blocks::POSITION,
                                Lowering::BlockAt => crate::blocks::BLOCK_AT,
                                Lowering::IsEmpty => crate::blocks::IS_EMPTY,
                                Lowering::SetBlock => crate::blocks::SET_BLOCK,
                                Lowering::CanEdit => crate::blocks::CAN_EDIT,
                                Lowering::BreakBlock => crate::blocks::BREAK_BLOCK,
                                Lowering::BlockAs => crate::blocks::BLOCK_AS,
                                Lowering::ClockNow => crate::blocks::CLOCK_NOW,
                                _ => crate::blocks::IS_NIGHT,
                            };
                            out.push(call(name, args, results));
                        }
                    }
                }
                Inst::Conserved { op, args, results } => {
                    use crate::glue_ext::*;
                    use patina_ir::ConservedOp as A;
                    used.amounts = true;
                    let mut text = |s: &str| {
                        let d = m.data(s.as_bytes().to_vec());
                        [Operand::Data(d), i32c(s.len() as i32)]
                    };
                    let (name, args) = match &op {
                        A::Mint { kind } => {
                            let key = self.amount_key(kind)?;
                            let mut a = vec![args[0].clone()];
                            a.extend(text(&key));
                            a.extend_from_slice(&args[1..]);
                            (AMOUNT_MINT, a)
                        }
                        A::Take {
                            unit: component,
                            var,
                        }
                        | A::Put {
                            unit: component,
                            var,
                        }
                        | A::ValueOf {
                            unit: component,
                            var,
                        } => {
                            let key = format!("{}:{}", self.key_ns, crate::decls::snake(component));
                            let mut a = vec![args[0].clone()];
                            a.extend(text(&key));
                            a.extend(text(var));
                            a.extend_from_slice(&args[1..]);
                            // A component a block keeps items or coins of: its cells
                            // are the block's, in a block's run [B3].
                            let on_block = self.block_cells.borrow().contains(component);
                            used.block_cells |= on_block;
                            let name = match (op, on_block) {
                                (A::Take { .. }, false) => AMOUNT_TAKE,
                                (A::Put { .. }, false) => AMOUNT_PUT,
                                (_, false) => AMOUNT_VALUE_OF,
                                (A::Take { .. }, true) => crate::block_cells::BLOCK_TAKE,
                                (A::Put { .. }, true) => crate::block_cells::BLOCK_PUT,
                                (_, true) => crate::block_cells::BLOCK_VALUE_OF,
                            };
                            (name, a)
                        }
                        // A cell the run names (`listings/7`): its path is the
                        // run's text, after the entity's id [A5].
                        A::TakeAt { unit: component }
                        | A::PutAt { unit: component }
                        | A::ValueOfAt { unit: component } => {
                            let key = format!("{}:{}", self.key_ns, crate::decls::snake(component));
                            let mut a = vec![args[0].clone()];
                            a.extend(text(&key));
                            a.extend_from_slice(&args[1..]);
                            let on_block = self.block_cells.borrow().contains(component);
                            used.block_cells |= on_block;
                            let name = match (op, on_block) {
                                (A::TakeAt { .. }, false) => AMOUNT_TAKE,
                                (A::PutAt { .. }, false) => {
                                    used.cells = true;
                                    AMOUNT_PUT_AT
                                }
                                (_, false) => AMOUNT_VALUE_OF,
                                (A::TakeAt { .. }, true) => crate::block_cells::BLOCK_TAKE,
                                (A::PutAt { .. }, true) => {
                                    used.cells = true;
                                    crate::block_cells::BLOCK_PUT_AT
                                }
                                (_, true) => crate::block_cells::BLOCK_VALUE_OF,
                            };
                            (name, a)
                        }
                        A::Split => (AMOUNT_SPLIT, args),
                        A::Merge => (AMOUNT_MERGE, args),
                        A::Burn => (AMOUNT_BURN, args),
                        A::HeldValue => (AMOUNT_HELD_VALUE, args),
                    };
                    out.push(crate::glue_ext::call(name, args, results));
                }
                // A draw from the world's seed [T4]: its place in the mod's
                // code, the mod's own name in it, so two mods never draw alike.
                Inst::HostOp { op, args, results } if op.name == host_ops::RANDOM => {
                    let site = op.int(0).unwrap_or_default();
                    used.random = true;
                    if self.draws.borrow().is_none() {
                        *self.draws.borrow_mut() = Some(m.global(0));
                    }
                    let site =
                        site ^ patina_host::fnv1a(self.mod_id.as_bytes(), patina_host::FNV_OFFSET);
                    let mut a = vec![Operand::I64(site as i64)];
                    a.extend(args);
                    out.push(crate::glue_ext::call(crate::world::RANDOM, a, results));
                }
                // A property of the run's block, read or set through its slot
                // [B2, E1]: a bool is carried as an `i32`, a whole number as an
                // `i64`.
                Inst::HostOp {
                    op,
                    args: _,
                    results,
                } if op.name == host_ops::PROP_GET => {
                    let name = op.text(0).unwrap_or_default().to_string();
                    let boolean = results
                        .first()
                        .is_some_and(|r| locals.get(r.0 as usize) == Some(&ValTy::I32));
                    self.cell_global(m);
                    used.props.insert((name.clone(), boolean, false));
                    out.push(crate::glue_ext::call(
                        &crate::blocks::prop_fn(&name, boolean, false),
                        vec![],
                        results,
                    ));
                }
                // A property of a block read as a type, through that type's slot
                // [B6; blocks-1].
                Inst::HostOp { op, args, results } if op.name == host_ops::PROP_OF => {
                    let key = op.text(0).unwrap_or_default().to_string();
                    let name = op.text(1).unwrap_or_default().to_string();
                    let boolean = results
                        .first()
                        .is_some_and(|r| locals.get(r.0 as usize) == Some(&ValTy::I32));
                    used.props_of.insert((key.clone(), name.clone(), boolean));
                    out.push(crate::glue_ext::call(
                        &crate::blocks::prop_of_fn(&key, &name, boolean),
                        args,
                        results,
                    ));
                }
                Inst::HostOp { op, args, results } if op.name == host_ops::PROP_SET => {
                    let name = op.text(0).unwrap_or_default().to_string();
                    let boolean = match args.first() {
                        Some(Operand::Local(x)) => locals.get(x.0 as usize) == Some(&ValTy::I32),
                        Some(Operand::I32(_)) => true,
                        _ => false,
                    };
                    self.cell_global(m);
                    used.props.insert((name.clone(), boolean, true));
                    out.push(crate::glue_ext::call(
                        &crate::blocks::prop_fn(&name, boolean, true),
                        args,
                        results,
                    ));
                }
                Inst::Emit {
                    component,
                    event,
                    public,
                    subject,
                    args,
                } => {
                    // An event a brain hears raises its signal too, by each
                    // name its brain files write [H6].
                    if let Some(names) = self.brain_events.get(&(component.clone(), event.clone()))
                    {
                        use crate::creature::Member;
                        self.creature_fns
                            .borrow_mut()
                            .insert((Member::RaiseEvent, String::new()));
                        for name in names {
                            let d = m.data(name.as_bytes().to_vec());
                            out.push(crate::glue_ext::call(
                                &Member::RaiseEvent.name(""),
                                vec![subject.clone(), Operand::Data(d), i32c(name.len() as i32)],
                                vec![],
                            ));
                        }
                    }
                    // An event a trait promises is the trait's event too, heard
                    // by any mod that names the trait [X3; crossmod-1 E1].
                    // One with values is raised with them, by the function that
                    // writes them out (below) [trait events, 2026-12-04].
                    let pair = (component.clone(), event.clone());
                    if self.trait_raises.contains_key(&pair) {
                        if args.is_empty() {
                            out.push(crate::glue_ext::call(
                                &emit_trait_name(&component, &event),
                                vec![subject.clone(), i32c(0), i32c(0)],
                                vec![],
                            ));
                        }
                        self.trait_emits.borrow_mut().insert(pair);
                    }
                    // An event with values, or one players' machines hear: a
                    // function of its own writes them out.
                    if !args.is_empty() || self.synced.contains(&(component.clone(), event.clone()))
                    {
                        self.emits
                            .borrow_mut()
                            .insert((component.clone(), event.clone()));
                        let mut all = vec![subject, i32c(i32::from(public))];
                        all.extend(args);
                        out.push(crate::glue_ext::call(
                            &emit_name(&component, &event),
                            all,
                            vec![],
                        ));
                        return Ok(());
                    }
                    let key = format!("{}.{event}", crate::decls::snake(&component));
                    let d = m.data(key.as_bytes().to_vec());
                    // A block's event is raised on its cell: the run's.
                    if self.blocks.contains(&component) {
                        out.push(crate::glue_ext::call(
                            crate::blocks::EMIT_BLOCK,
                            vec![
                                Operand::Data(d),
                                i32c(key.len() as i32),
                                i32c(i32::from(public)),
                                i32c(0),
                                i32c(0),
                            ],
                            vec![],
                        ));
                        return Ok(());
                    }
                    used.emit = true;
                    out.push(crate::glue_ext::call(
                        crate::glue_ext::EMIT,
                        vec![
                            subject,
                            Operand::Data(d),
                            i32c(key.len() as i32),
                            i32c(i32::from(public)),
                        ],
                        vec![],
                    ));
                }
                Inst::RunBegin => {
                    used.runs = true;
                    out.push(crate::glue_ext::call(
                        crate::glue_ext::RUN_BEGIN,
                        vec![],
                        vec![],
                    ));
                }
                Inst::RunEnd { ok } => {
                    used.runs = true;
                    out.push(crate::glue_ext::call(
                        crate::glue_ext::RUN_END,
                        vec![ok],
                        vec![],
                    ));
                }
                Inst::Fault {
                    site,
                    reason,
                    subject,
                    text,
                } => {
                    used.fault = true;
                    // The reason the run worked out, or the words alone.
                    let [at, len] = match text {
                        Some(t) => t,
                        None => {
                            let len = reason.len() as i32;
                            [Operand::Data(m.data(reason.into_bytes())), i32c(len)]
                        }
                    };
                    out.push(Inst::Call {
                        callee: Callee::Func(FAULT.into()),
                        args: vec![at, len, i32c(site as i32), subject.unwrap_or(i64c(0))],
                        results: vec![],
                    });
                    out.push(Inst::Trap);
                }
                other => out.push(other),
            }
        }
        Ok(())
    }

    /// `patina.host.fault(reason, len, site, subject)`: say why the run is about to
    /// fail, so the problem carries the reason, the line and the entity.
    fn fault(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.iface("manifold:core/diagnostics");
        let (callee, sig) = self.import(m, &iface, "failing")?;
        let at = self.types.param_of(&iface, "failing", "at")?;
        let mapped = self.types.case(&at, "mapped")?;
        let mut b = FnBuilder::new(
            FAULT,
            vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64],
            vec![],
        );
        // reason; at: mapped(site); subject: some(id).
        let mut args = vec![
            l(b.param(0)),
            l(b.param(1)),
            i32c(mapped as i32),
            l(b.param(2)),
        ];
        let fill = sig.params.len().saturating_sub(args.len() + 2);
        args.extend(
            sig.params[args.len()..args.len() + fill]
                .iter()
                .map(|t| zero(*t)),
        );
        args.push(i32c(1));
        args.push(l(b.param(3)));
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`REPORT`]: `diagnostics.report(reason, at: mapped(site), subject: some(id))`,
    /// as [`FAULT`] calls `failing`, without failing the run (E8).
    pub(crate) fn report_fn(&self, m: &mut Module) -> Result<Function, String> {
        if !self
            .bundle
            .description
            .features
            .get("reported_problems")
            .copied()
            .unwrap_or(false)
        {
            return Err(
                "this engine has no problem a run reports and goes on (`reported_problems`, E8): client code's faults aren't built against it"
                    .into(),
            );
        }
        let iface = self.iface("manifold:core/diagnostics");
        let (callee, sig) = self.import(m, &iface, "report")?;
        let at = self.types.param_of(&iface, "report", "at")?;
        let mapped = self.types.case(&at, "mapped")?;
        let mut b = FnBuilder::new(
            REPORT,
            vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64],
            vec![],
        );
        // reason; at: mapped(site); subject: some(id).
        let mut args = vec![
            l(b.param(0)),
            l(b.param(1)),
            i32c(mapped as i32),
            l(b.param(2)),
        ];
        let fill = sig.params.len().saturating_sub(args.len() + 2);
        args.extend(
            sig.params[args.len()..args.len() + fill]
                .iter()
                .map(|t| zero(*t)),
        );
        args.push(i32c(1));
        args.push(l(b.param(3)));
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`patina_ir::PRINT`] at `level` (0 info, 1 warn, 2 error): the text to
    /// `diagnostics.log` at that level, at the print's site.
    pub fn print_fn(&self, m: &mut Module, level: u8) -> Result<Function, String> {
        let iface = self.iface("manifold:core/diagnostics");
        let (callee, sig) = self.import(m, &iface, "log")?;
        let levels = self.types.param_of(&iface, "log", "level")?;
        let case = self.types.case(
            &levels,
            ["info", "warn", "error"][usize::from(level.min(2))],
        )?;
        let at = self.types.param_of(&iface, "log", "at")?;
        let mapped = self.types.case(&at, "mapped")?;
        let mut b = FnBuilder::new(
            format!("{}{level}", patina_ir::PRINT),
            vec![ValTy::I32, ValTy::I32, ValTy::I32],
            vec![],
        );
        // level; message; at: mapped(site).
        let mut args = vec![
            i32c(case as i32),
            l(b.param(0)),
            l(b.param(1)),
            i32c(mapped as i32),
            l(b.param(2)),
        ];
        args.extend(
            sig.params[args.len().min(sig.params.len())..]
                .iter()
                .map(|t| zero(*t)),
        );
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`patina_ir::PRINT_TEXT`] at `level`: a message (text for each reader) to
    /// `diagnostics.log-text`, which writes its key and arguments (screens-text-1
    /// E5); on a host without it, the message's key to `diagnostics.log`.
    pub fn print_text_fn(&self, m: &mut Module, level: u8) -> Result<Function, String> {
        let iface = self.iface("manifold:core/diagnostics");
        if abi::import_sig(self.types.resolve, &iface, "log-text").is_err() {
            // The log takes words only: the message's key, then `print`.
            let words = format!("{}{level}", patina_ir::PRINT);
            if m.function(&words).is_none() {
                let f = self.print_fn(m, level)?;
                m.functions.push(f);
            }
            let mut b = FnBuilder::new(
                format!("{}{level}", patina_ir::PRINT_TEXT),
                vec![ValTy::I32, ValTy::I32, ValTy::I32],
                vec![],
            );
            let (ptr, len, site) = (b.param(0), b.param(1), b.param(2));
            let key = b.call_fn(
                patina_ir::text::KEY,
                vec![l(ptr), l(len)],
                &[ValTy::I32, ValTy::I32],
            );
            b.call_fn(&words, vec![l(key[0]), l(key[1]), l(site)], &[]);
            b.ret(vec![]);
            return Ok(b.finish());
        }
        let (callee, sig) = self.import(m, &iface, "log-text")?;
        let levels = self.types.param_of(&iface, "log-text", "level")?;
        let case = self.types.case(
            &levels,
            ["info", "warn", "error"][usize::from(level.min(2))],
        )?;
        let at = self.types.param_of(&iface, "log-text", "at")?;
        let mapped = self.types.case(&at, "mapped")?;
        let mut b = FnBuilder::new(
            format!("{}{level}", patina_ir::PRINT_TEXT),
            vec![ValTy::I32, ValTy::I32, ValTy::I32],
            vec![],
        );
        // level; text; at: mapped(site).
        let mut args = vec![
            i32c(case as i32),
            l(b.param(0)),
            l(b.param(1)),
            i32c(mapped as i32),
            l(b.param(2)),
        ];
        args.extend(
            sig.params[args.len().min(sig.params.len())..]
                .iter()
                .map(|t| zero(*t)),
        );
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `find_player(body) -> (found, peer, hi, lo)`: the connected player whose body
    /// is `body`.
    fn find_player(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.iface("manifold:entity/entity");
        let ret = self.types.result_of(&iface, "players")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let list = ok.ok_or("players returns no list")?;
        let entry = self.types.list_element(&list)?;
        let entry_size = self.types.size(&entry);
        let (player_off, player_ref) = self.types.field(&entry, "player")?;
        let (peer_off, _) = self.types.field(&player_ref, "peer")?;
        let (id_off, player_id) = self.types.field(&player_ref, "id")?;
        let (hi_off, _) = self.types.field(&player_id, "high")?;
        let (lo_off, _) = self.types.field(&player_id, "low")?;
        let (body_off, body) = self.types.field(&entry, "body")?;
        let (body_po, entity_ref) = self.types.option_payload(&body)?;
        let (entity_off, _) = self.types.field(&entity_ref, "entity")?;

        let mut b = FnBuilder::new(
            FIND_PLAYER,
            vec![ValTy::I64],
            vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64],
        );
        let user = b.param(0);
        // One lookup by body when the host has it (E13); else everyone's list.
        if self.resolved.player_lookup {
            let (found, e, at) = self.player_entry(
                m,
                &mut b,
                "player-of",
                vec![l(user)],
                "the player could not be found",
            )?;
            let none = b.un(UnOp::Eqz, ValTy::I32, l(found));
            b.if_(l(none), |b| b.ret(vec![i32c(0), i64c(0), i64c(0), i64c(0)]));
            let peer = b.load(MemTy::I64, l(e), at.peer);
            let hi = b.load(MemTy::I64, l(e), at.high);
            let lo = b.load(MemTy::I64, l(e), at.low);
            b.ret(vec![i32c(1), l(peer), l(hi), l(lo)]);
            return Ok(b.finish());
        }
        let (callee, sig) = self.import(m, &iface, "players")?;
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(4), 8);
        let args = vec![l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_read(&mut b, m, &ret, rp, "the players could not be read")?;
        let ptr = b.load(MemTy::I32, l(rp), po);
        let n = b.load(MemTy::I32, l(rp), po + 4);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Mul, l(i), i32c(entry_size as i32));
            let e = b.bin32(BinOp::Add, l(ptr), l(at));
            let has_body = b.load(MemTy::U8, l(e), body_off);
            b.if_(l(has_body), |b| {
                let ent = b.load(MemTy::I64, l(e), body_off + body_po + entity_off);
                let same = b.bin64(BinOp::Eq, l(ent), l(user));
                b.if_(l(same), |b| {
                    let peer = b.load(MemTy::I64, l(e), player_off + peer_off);
                    let hi = b.load(MemTy::I64, l(e), player_off + id_off + hi_off);
                    let lo = b.load(MemTy::I64, l(e), player_off + id_off + lo_off);
                    b.ret(vec![i32c(1), l(peer), l(hi), l(lo)]);
                });
            });
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        b.ret(vec![i32c(0), i64c(0), i64c(0), i64c(0)]);
        Ok(b.finish())
    }

    // ---- the handler system ------------------------------------------------------------

    /// `patina.sys.entity(bundle)`: the declared handler system (script-host-access
    /// §1.1, as built). The engine fills its inbox with the records of the kinds the
    /// declarations name: `HostEvent::Entity` records (a use, a touch) and
    /// `HostEvent::ScriptEvent` records (the mod's own events). Each record is handled
    /// in its own nested run and marked handled there, so a run that fails undoes only
    /// its record, which the engine drops (a strike), and delivers the records after
    /// it again. First, the entity ops the apply pass refused are logged.
    pub fn entity_system(
        &self,
        m: &mut Module,
        dispatches: &[UseDispatch<'_>],
        requests: &[crate::requests::RequestDispatch<'_>],
        closes: &[crate::screens::CloseDispatch<'_>],
        frames: &[Frame<'_>],
        items: &[crate::item_kinds::ItemRun<'_>],
    ) -> Result<Function, String> {
        let v = &self.resolved.version;
        let host_events = format!("manifold:core/host-events@{v}");
        let journal = format!("manifold:core/journal@{v}");
        let (take, take_sig) = self.import(m, &host_events, "take-events")?;
        let (handled, handled_sig) = self.import(m, &host_events, "handled")?;
        let (begin, _) = self.import(m, &journal, "begin")?;
        let (commit, _) = self.import(m, &journal, "commit")?;
        // A component's catch-ups [B5; catchup-countdown]: one record holds every
        // entity of a component that came back, each run in its own nested run and
        // marked as a part when it commits, so a failed one is undone and said
        // alone; the time away is in ticks, and the handler hears seconds.
        let catch_ups: Vec<(&UseDispatch<'_>, u64, Option<u32>)> = dispatches
            .iter()
            .filter(|d| d.event == DispatchEvent::CatchUp)
            .map(|d| {
                let c = frames[d.component].component;
                let key = frames[d.component].parts[0].key(self.key_ns);
                let timer = c
                    .handlers
                    .iter()
                    .find(|h| h.every.is_some())
                    .map(|h| crate::timers::timer_id(&h.qualified));
                (d, crate::decls::type_id(&key), timer)
            })
            .collect();
        let catch_up = match (catch_ups.is_empty(), self.resolved.component_catch_up) {
            (true, _) => None,
            (false, None) => return Err("this engine delivers no component catch-ups".into()),
            (false, Some((_, _, index))) => {
                let time = format!("manifold:world/world-time@{v}");
                Some((
                    index,
                    self.import(m, &host_events, "handled-parts")?.0,
                    self.import(m, &time, "tick-rate")?.0,
                ))
            }
        };

        let mut b = FnBuilder::new("patina.sys.entity", vec![ValTy::I32], vec![]);
        let handle = b.param(0);
        b.emit(Inst::SetGlobal(self.bundle_global, l(handle)));
        self.no_timer_runs(&mut b);
        if self.logs_refusals {
            b.call_fn(crate::glue_ext::LOG_REFUSALS, vec![], &[]);
        }

        // The records waiting for this system.
        let te = Self::alloc(&mut b, 8, 4);
        let args = vec![l(te)];
        self.checked(&take_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: take,
            args,
            results: vec![],
        });
        let ptr = b.load(MemTy::I32, l(te), 0);
        let len = b.load(MemTy::I32, l(te), 4);
        let empty = b.un(UnOp::Eqz, ValTy::I32, l(len));
        b.if_(l(empty), |b| b.ret(vec![]));
        let p = b.set(ValTy::I32, Expr::Op(l(ptr)));
        let count = read_varint32(&mut b, p);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        self.checked(&handled_sig, &[i32c(1)], &b)?;

        let schemas = &self.bundle.schemas;
        let record = schemas.fields("HostEventRecord")?.to_vec();
        let entity_fields = |name: &str| -> Result<(u32, Vec<patina_host::schema::Field>), String> {
            let v = schemas.variant("EntityEvent", name)?.clone();
            let Payload::Struct(fields) = &v.payload else {
                return Err(format!("`EntityEvent::{name}` carries no fields"));
            };
            Ok((v.index, fields.clone()))
        };
        let (interacted_index, interacted_fields) = entity_fields("Interacted")?;
        // An item's activity [items-1]: its fields, and each item's kind's key.
        let item_active = if items.is_empty() {
            None
        } else {
            Some(entity_fields("ItemActive")?)
        };
        let item_keys: Vec<(Operand, Operand)> =
            items.iter().map(|r| Self::text(m, &r.kind)).collect();
        let touched = match self.resolved.touch_event {
            Some(_) => Some(entity_fields("Touched")?),
            None => None,
        };
        let given = match self.resolved.given_event {
            Some(_) if dispatches.iter().any(|d| d.event == DispatchEvent::Given) => {
                Some(entity_fields("Given")?)
            }
            _ => None,
        };
        let picked = match self.resolved.picked_up_event {
            Some(_)
                if dispatches
                    .iter()
                    .any(|d| d.event == DispatchEvent::PickedUp) =>
            {
                Some(entity_fields("PickedUp")?)
            }
            _ => None,
        };
        let killed = match self.resolved.killed_event {
            Some(_) if dispatches.iter().any(|d| d.event == DispatchEvent::Killed) => {
                Some(entity_fields("Killed")?)
            }
            _ => None,
        };
        // What a body crafted, placed and broke [base-lib-4, E16].
        let crafted = match self.resolved.crafted_event {
            Some(_) if dispatches.iter().any(|d| d.event == DispatchEvent::Crafted) => {
                Some(entity_fields("Crafted")?)
            }
            _ => None,
        };
        let mut block_records = Vec::new();
        for (event, bound, variant) in [
            (
                DispatchEvent::BlockPlaced,
                self.resolved.block_placed_event,
                "BlockPlaced",
            ),
            (
                DispatchEvent::BlockBroken,
                self.resolved.block_broken_event,
                "BlockBroken",
            ),
        ] {
            if bound.is_some() && dispatches.iter().any(|d| d.event == event) {
                let (index, fields) = entity_fields(variant)?;
                block_records.push((event, index, fields));
            }
        }
        // A zone entered or left [item 657].
        let mut zone_records = Vec::new();
        for (event, bound, variant) in [
            (
                DispatchEvent::ZoneEntered,
                self.resolved.zone_entered_event,
                "ZoneEntered",
            ),
            (
                DispatchEvent::ZoneLeft,
                self.resolved.zone_left_event,
                "ZoneLeft",
            ),
        ] {
            if bound.is_some() && dispatches.iter().any(|d| d.event == event) {
                let (index, fields) = entity_fields(variant)?;
                zone_records.push((event, index, fields));
            }
        }
        if !block_records.is_empty() {
            let f = self.block_key_fn(m)?;
            add_once(m, f);
        }
        let brain_changes = [
            (
                DispatchEvent::ActivityChanged,
                self.resolved.activity_changed_event,
                "ActivityChanged",
            ),
            (
                DispatchEvent::TargetChanged,
                self.resolved.target_changed_event,
                "TargetChanged",
            ),
        ];
        let mut brain_fields = Vec::new();
        for (event, resolved, variant) in brain_changes {
            if resolved.is_some() && dispatches.iter().any(|d| d.event == event) {
                let (index, fields) = entity_fields(variant)?;
                brain_fields.push((event, index, fields));
            }
        }
        let settings = match self.resolved.settings_changed_event {
            Some(_)
                if dispatches
                    .iter()
                    .any(|d| d.event == DispatchEvent::SettingsChanged) =>
            {
                Some(entity_fields("SettingsChanged")?)
            }
            _ => None,
        };
        let script_fields = match self.resolved.script_event {
            Some(_) => {
                let v = schemas.variant("HostEvent", "ScriptEvent")?.clone();
                match &v.payload {
                    Payload::Struct(f) => Some(f.clone()),
                    _ => return Err("`HostEvent::ScriptEvent` carries no fields".into()),
                }
            }
            None => None,
        };
        // A tick's summed raises of an event whose value's case sums, as one
        // record (`ScriptEventSummed`, E4): heard where such an event is.
        let summed_fields = match self.resolved.script_event_summed {
            Some(_)
                if dispatches
                    .iter()
                    .any(|d| d.event.key().is_some_and(|k| self.summed_keys.contains(k))) =>
            {
                let v = schemas.variant("HostEvent", "ScriptEventSummed")?.clone();
                match &v.payload {
                    Payload::Struct(f) => Some((f.clone(), self.sum_global(m))),
                    _ => return Err("`HostEvent::ScriptEventSummed` carries no fields".into()),
                }
            }
            _ => None,
        };
        let mut keys: Vec<(String, patina_ir::DataId)> = Vec::new();
        for d in dispatches {
            if let Some(k) = d.event.key()
                && !keys.iter().any(|(have, _)| have == k)
            {
                keys.push((k.to_string(), m.data(k.as_bytes().to_vec())));
            }
        }
        // A trait's event (`HostEvent::TraitEvent`), heard by the script events'
        // bit where a component hears one: the record's variant and fields, and the
        // keys heard [crossmod-1 E1].
        let mut trait_keys: Vec<(String, patina_ir::DataId)> = Vec::new();
        for d in dispatches {
            if let DispatchEvent::Trait(k) = &d.event
                && !trait_keys.iter().any(|(have, _)| have == k)
            {
                trait_keys.push((k.clone(), m.data(k.as_bytes().to_vec())));
            }
        }
        let trait_fields = match trait_keys.is_empty() {
            true => None,
            false => {
                let v = schemas.variant("HostEvent", "TraitEvent")?.clone();
                match &v.payload {
                    Payload::Struct(f) => Some((v.index, f.clone())),
                    _ => return Err("`HostEvent::TraitEvent` carries no fields".into()),
                }
            }
        };
        // The damage pipeline's events of the entity itself, for the components that
        // hear them through `Vitals` [base-lib-2].
        let mut vitals = Vec::new();
        for (vital, ..) in &self.resolved.vitals_events {
            if !dispatches
                .iter()
                .any(|d| d.event == DispatchEvent::Vital(*vital))
            {
                continue;
            }
            let (index, fields) = entity_fields(vital.payload())?;
            vitals.push((*vital, index, fields));
        }
        // An entity that reached its path's end, for the components that hear it.
        let arrived = match self.resolved.arrived {
            Some((_, _, index, kind))
                if dispatches.iter().any(|d| d.event == DispatchEvent::Arrived) =>
            {
                Some((index, kind, entity_fields("PathDone")?.1))
            }
            _ => None,
        };
        // A client's request [A7]: the record's fields, and each request's name and
        // its component's key.
        let request = match self.resolved.request_event {
            Some(rv) if !requests.is_empty() => {
                let v = schemas.variant("HostEvent", "Request")?.clone();
                match &v.payload {
                    Payload::Struct(f) => Some((rv, f.clone())),
                    // A record carried as one value: its fields.
                    Payload::Tuple(t) if t.len() == 1 => match &t[0] {
                        STy::Ref(r) => Some((rv, schemas.fields(r)?.to_vec())),
                        _ => return Err("`HostEvent::Request` carries no record".into()),
                    },
                    _ => return Err("`HostEvent::Request` carries no record".into()),
                }
            }
            _ => None,
        };
        // A screen's close [C5; items-screens-1]: the record's fields, and the keys
        // of the screens the mod knows are about the world.
        let closed = match self.resolved.screen_closed {
            Some((_, cv)) if !closes.is_empty() => {
                let v = schemas.variant("HostEvent", "ScreenClosed")?.clone();
                match &v.payload {
                    Payload::Struct(f) => Some((cv, f.clone())),
                    _ => return Err("`HostEvent::ScreenClosed` carries no fields".into()),
                }
            }
            _ => None,
        };
        let world_screens: Vec<(patina_ir::DataId, usize)> = match closed {
            Some(_) => self
                .world_screens
                .borrow()
                .iter()
                .map(|k| (m.data(k.as_bytes().to_vec()), k.len()))
                .collect(),
            None => Vec::new(),
        };
        let request_names: Vec<(patina_ir::DataId, String)> = requests
            .iter()
            .map(|r| {
                (
                    m.data(r.name().as_bytes().to_vec()),
                    frames[r.component].parts[0].key(self.key_ns),
                )
            })
            .collect();
        // Each component that hears `settings_changed`: its settings part's key,
        // which the event names [dec:71-76].
        let settings_keys: Vec<(usize, Operand, i32)> = dispatches
            .iter()
            .filter(|d| d.event == DispatchEvent::SettingsChanged)
            .filter_map(|d| {
                let part = frames[d.component].parts.iter().find(|p| p.settings)?;
                let key = part.key(self.key_ns);
                Some((
                    d.component,
                    Operand::Data(m.data(key.as_bytes().to_vec())),
                    key.len() as i32,
                ))
            })
            .collect();
        let mut skips = Skips::new(schemas);
        let mut failure: Result<(), String> = Ok(());
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(count));
            b.emit(Inst::BrIf(l(done), 1));
            b.call(begin.clone(), vec![], &[ValTy::I32]);
            for f in &record {
                if f.name != "event" {
                    skips.skip(b, &f.ty, p);
                    continue;
                }
                let d = read_varint32(b, p);
                let is_entity = b.bin32(
                    BinOp::Eq,
                    l(d),
                    i32c(self.resolved.entity_record_variant as i32),
                );
                let is_script = match self.resolved.script_event {
                    Some(sv) => b.bin32(BinOp::Eq, l(d), i32c(sv as i32)),
                    None => b.set(ValTy::I32, Expr::Op(i32c(0))),
                };
                let not_entity = b.un(UnOp::Eqz, ValTy::I32, l(is_entity));
                let script_only = b.bin32(BinOp::And, l(not_entity), l(is_script));
                let not_script = b.un(UnOp::Eqz, ValTy::I32, l(is_script));
                let mut neither = b.bin32(BinOp::And, l(not_entity), l(not_script));
                let is_request = request.as_ref().map(|(rv, _)| {
                    let is = b.bin32(BinOp::Eq, l(d), i32c(*rv as i32));
                    let not = b.un(UnOp::Eqz, ValTy::I32, l(is));
                    neither = b.bin32(BinOp::And, l(neither), l(not));
                    is
                });
                let is_closed = closed.as_ref().map(|(cv, _)| {
                    let is = b.bin32(BinOp::Eq, l(d), i32c(*cv as i32));
                    let not = b.un(UnOp::Eqz, ValTy::I32, l(is));
                    neither = b.bin32(BinOp::And, l(neither), l(not));
                    is
                });
                let is_trait = trait_fields.as_ref().map(|(tv, _)| {
                    let is = b.bin32(BinOp::Eq, l(d), i32c(*tv as i32));
                    let not = b.un(UnOp::Eqz, ValTy::I32, l(is));
                    neither = b.bin32(BinOp::And, l(neither), l(not));
                    is
                });
                let is_catch_up = catch_up.as_ref().map(|(cv, _, _)| {
                    let is = b.bin32(BinOp::Eq, l(d), i32c(*cv as i32));
                    let not = b.un(UnOp::Eqz, ValTy::I32, l(is));
                    neither = b.bin32(BinOp::And, l(neither), l(not));
                    is
                });
                let is_summed = match (&summed_fields, self.resolved.script_event_summed) {
                    (Some(_), Some(sv)) => {
                        let is = b.bin32(BinOp::Eq, l(d), i32c(sv as i32));
                        let not = b.un(UnOp::Eqz, ValTy::I32, l(is));
                        neither = b.bin32(BinOp::And, l(neither), l(not));
                        Some(is)
                    }
                    _ => None,
                };
                b.if_(l(is_entity), |b| {
                    // `Entity { event }`: the bytes are a postcard `EntityEvent`.
                    let n = read_varint32(b, p);
                    let end = b.bin32(BinOp::Add, l(p), l(n));
                    let ed = read_varint32(b, p);
                    let is = b.bin32(BinOp::Eq, l(ed), i32c(interacted_index as i32));
                    b.if_(l(is), |b| {
                        if let Err(e) = self.entity_event(
                            b,
                            &interacted_fields,
                            p,
                            handle,
                            dispatches,
                            frames,
                            &mut skips,
                            false,
                        ) {
                            failure = Err(e);
                        }
                    });
                    if let Some((touched_index, fields)) = &touched {
                        let is = b.bin32(BinOp::Eq, l(ed), i32c(*touched_index as i32));
                        b.if_(l(is), |b| {
                            if let Err(e) = self.entity_event(
                                b, fields, p, handle, dispatches, frames, &mut skips, true,
                            ) {
                                failure = Err(e);
                            }
                        });
                    }
                    if let Some((active_index, fields)) = &item_active {
                        let is = b.bin32(BinOp::Eq, l(ed), i32c(*active_index as i32));
                        b.if_(l(is), |b| {
                            if let Err(e) = self.item_active_event(
                                b, fields, p, handle, items, &item_keys, &mut skips,
                            ) {
                                failure = Err(e);
                            }
                        });
                    }
                    if let Some((given_index, fields)) = &given {
                        let is = b.bin32(BinOp::Eq, l(ed), i32c(*given_index as i32));
                        b.if_(l(is), |b| {
                            if let Err(e) = self
                                .given_event(b, fields, p, handle, dispatches, frames, &mut skips)
                            {
                                failure = Err(e);
                            }
                        });
                    }
                    if let Some((picked_index, fields)) = &picked {
                        let is = b.bin32(BinOp::Eq, l(ed), i32c(*picked_index as i32));
                        b.if_(l(is), |b| {
                            if let Err(e) = self.picked_up_event(
                                b, fields, p, handle, dispatches, frames, &mut skips,
                            ) {
                                failure = Err(e);
                            }
                        });
                    }
                    if let Some((index, fields)) = &crafted {
                        let is = b.bin32(BinOp::Eq, l(ed), i32c(*index as i32));
                        b.if_(l(is), |b| {
                            if let Err(e) = self
                                .crafted_event(b, fields, p, handle, dispatches, frames, &mut skips)
                            {
                                failure = Err(e);
                            }
                        });
                    }
                    for (event, index, fields) in &block_records {
                        let is = b.bin32(BinOp::Eq, l(ed), i32c(*index as i32));
                        b.if_(l(is), |b| {
                            if let Err(e) = self.block_event(
                                b, fields, p, handle, dispatches, frames, &mut skips, event,
                            ) {
                                failure = Err(e);
                            }
                        });
                    }
                    for (event, index, fields) in &zone_records {
                        let is = b.bin32(BinOp::Eq, l(ed), i32c(*index as i32));
                        b.if_(l(is), |b| {
                            if let Err(e) = self.zone_event(
                                b, fields, p, handle, dispatches, frames, &mut skips, event,
                            ) {
                                failure = Err(e);
                            }
                        });
                    }
                    if let Some((killed_index, fields)) = &killed {
                        let is = b.bin32(BinOp::Eq, l(ed), i32c(*killed_index as i32));
                        b.if_(l(is), |b| {
                            if let Err(e) = self
                                .killed_event(b, fields, p, handle, dispatches, frames, &mut skips)
                            {
                                failure = Err(e);
                            }
                        });
                    }
                    if let Some((index, fields)) = &settings {
                        let is = b.bin32(BinOp::Eq, l(ed), i32c(*index as i32));
                        b.if_(l(is), |b| {
                            if let Err(e) = self.settings_changed_event(
                                b,
                                fields,
                                p,
                                handle,
                                dispatches,
                                frames,
                                &settings_keys,
                                &mut skips,
                            ) {
                                failure = Err(e);
                            }
                        });
                    }
                    for (vital, index, fields) in &vitals {
                        let is = b.bin32(BinOp::Eq, l(ed), i32c(*index as i32));
                        b.if_(l(is), |b| {
                            if let Err(e) = self.vital_event(
                                b, *vital, fields, p, handle, dispatches, frames, &mut skips,
                            ) {
                                failure = Err(e);
                            }
                        });
                    }
                    for (event, index, fields) in &brain_fields {
                        let is = b.bin32(BinOp::Eq, l(ed), i32c(*index as i32));
                        b.if_(l(is), |b| {
                            if let Err(e) = self.brain_changed_event(
                                b, event, fields, p, handle, dispatches, frames, &mut skips,
                            ) {
                                failure = Err(e);
                            }
                        });
                    }
                    if let Some((index, kind, fields)) = &arrived {
                        let is = b.bin32(BinOp::Eq, l(ed), i32c(*index as i32));
                        b.if_(l(is), |b| {
                            if let Err(e) = self.entity_alone(
                                b,
                                fields,
                                "follower",
                                Some(*kind),
                                p,
                                handle,
                                dispatches,
                                frames,
                                &mut skips,
                            ) {
                                failure = Err(e);
                            }
                        });
                    }
                    b.assign(p, Expr::Op(l(end)));
                });
                b.if_(l(script_only), |b| {
                    if let Some(fields) = &script_fields
                        && let Err(e) = self.script_event(
                            b, fields, p, handle, dispatches, frames, &mut skips, &keys, None,
                        )
                    {
                        failure = Err(e);
                    }
                });
                if let (Some(is), Some((fields, g))) = (is_summed, &summed_fields) {
                    b.if_(l(is), |b| {
                        if let Err(e) = self.script_event(
                            b,
                            fields,
                            p,
                            handle,
                            dispatches,
                            frames,
                            &mut skips,
                            &keys,
                            Some(*g),
                        ) {
                            failure = Err(e);
                        }
                    });
                }
                if let (Some(is), Some((_, fields))) = (is_trait, &trait_fields) {
                    b.if_(l(is), |b| {
                        if let Err(e) = self.trait_event(
                            b,
                            fields,
                            p,
                            handle,
                            dispatches,
                            frames,
                            &mut skips,
                            &trait_keys,
                        ) {
                            failure = Err(e);
                        }
                    });
                }
                if let (Some(is), Some((_, parts, rate))) = (is_catch_up, &catch_up) {
                    b.if_(l(is), |b| {
                        self.catch_up_record(
                            b, p, handle, &begin, &commit, parts, rate, &catch_ups, frames,
                        );
                    });
                }
                if let (Some(is), Some((_, fields))) = (is_request, &request) {
                    b.if_(l(is), |b| {
                        if let Err(e) = self.request_record(
                            b,
                            fields,
                            p,
                            handle,
                            requests,
                            &request_names,
                            frames,
                            &mut skips,
                        ) {
                            failure = Err(e);
                        }
                    });
                }
                if let (Some(is), Some((_, fields))) = (is_closed, &closed) {
                    b.if_(l(is), |b| {
                        if let Err(e) = self.closed_record(
                            b,
                            fields,
                            p,
                            handle,
                            closes,
                            frames,
                            &mut skips,
                            &world_screens,
                        ) {
                            failure = Err(e);
                        }
                    });
                }
                // The inbox holds only the kinds the system declares, each read
                // above; another's payload can't be walked [rung 13].
                b.if_(l(neither), |b| {
                    b.call_fn(codec::UNKNOWN, vec![], &[]);
                    b.emit(Inst::Trap);
                });
            }
            b.emit(Inst::Call {
                callee: handled.clone(),
                args: vec![i32c(1)],
                results: vec![],
            });
            b.call(commit.clone(), vec![], &[ValTy::I32]);
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        failure?;
        b.ret(vec![]);
        for f in skips.finish()? {
            add_once(m, f);
        }
        Ok(b.finish())
    }

    /// An entity event's `target`, other entity and kind, read from `fields`: an
    /// `Interacted` (`target`, `user`, `kind`) or a `Touched` (`target`, `by`,
    /// `kind`). A use (a press, or a hold that completed) or a touch that started
    /// goes to every component that handles it.
    #[allow(clippy::too_many_arguments)]
    fn entity_event(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
        skips: &mut Skips<'_>,
        touch: bool,
    ) -> Result<(), String> {
        let mut target = None;
        let mut other = None;
        let mut kind = None;
        for f in fields {
            match (f.name.as_str(), &f.ty) {
                ("target" | "user" | "by", STy::Ref(r)) => {
                    let ref_fields = self.bundle.schemas.fields(r)?;
                    let mut pair = (None, None);
                    for rf in ref_fields {
                        match (rf.name.as_str(), &rf.ty) {
                            ("entity", STy::Prim(Prim::U64)) => pair.0 = Some(read_varint(b, p)),
                            ("id", STy::Prim(Prim::U64)) => pair.1 = Some(read_varint(b, p)),
                            _ => skips.skip(b, &rf.ty, p),
                        }
                    }
                    let pair = (
                        pair.0.ok_or("an entity reference without its handle")?,
                        pair.1.ok_or("an entity reference without its id")?,
                    );
                    if f.name == "target" {
                        target = Some(pair);
                    } else {
                        other = Some(pair);
                    }
                }
                ("kind", STy::Ref(_)) => kind = Some(read_varint32(b, p)),
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let (Some(target), Some(other), Some(kind)) = (target, other, kind) else {
            return Err("an entity event lacks its target, other entity or kind".into());
        };
        let fires = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let kinds: Vec<u32> = if touch {
            self.resolved
                .touch_event
                .map(|t| vec![t.3])
                .unwrap_or_default()
        } else {
            self.resolved.use_kinds.clone()
        };
        for k in kinds {
            let is = b.bin32(BinOp::Eq, l(kind), i32c(k as i32));
            b.assign(fires, Expr::Bin(BinOp::Or, ValTy::I32, l(fires), l(is)));
        }
        let want = if touch {
            DispatchEvent::Touch
        } else {
            DispatchEvent::Use
        };
        b.if_(l(fires), |b| {
            for d in dispatches.iter().filter(|d| d.event == want) {
                b.call_fn(
                    &dispatch_name(&frames[d.component], &d.event),
                    vec![l(handle), l(target.0), l(target.1), l(other.0), l(other.1)],
                    &[],
                );
            }
        });
        Ok(())
    }

    /// A gift: `Given { target, by, peer, item, count, uid, section, index }`, to
    /// each component that hears it, with where the items landed in the
    /// receiver's own container [H6].
    #[allow(clippy::too_many_arguments)]
    fn given_event(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
        skips: &mut Skips<'_>,
    ) -> Result<(), String> {
        let (mut target, mut by, mut item, mut count, mut section, mut index) =
            (None, None, None, None, None, None);
        let text = |b: &mut FnBuilder| {
            let n = read_varint32(b, p);
            let at = b.set(ValTy::I32, Expr::Op(l(p)));
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
            (at, n)
        };
        for f in fields {
            match (f.name.as_str(), &f.ty) {
                ("target" | "by", STy::Ref(r)) => {
                    let mut pair = (None, None);
                    for rf in self.bundle.schemas.fields(r)? {
                        match (rf.name.as_str(), &rf.ty) {
                            ("entity", STy::Prim(Prim::U64)) => pair.0 = Some(read_varint(b, p)),
                            ("id", STy::Prim(Prim::U64)) => pair.1 = Some(read_varint(b, p)),
                            _ => skips.skip(b, &rf.ty, p),
                        }
                    }
                    let pair = (
                        pair.0.ok_or("an entity reference without its handle")?,
                        pair.1.ok_or("an entity reference without its id")?,
                    );
                    if f.name == "target" {
                        target = Some(pair);
                    } else {
                        by = Some(pair);
                    }
                }
                ("item", _) => item = Some(text(b)),
                ("section", _) => section = Some(text(b)),
                ("count", _) => count = Some(read_varint32(b, p)),
                ("index", _) => index = Some(read_varint32(b, p)),
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let (Some(target), Some(by), Some(item), Some(count), Some(section), Some(index)) =
            (target, by, item, count, section, index)
        else {
            return Err("a gift's event lacks its target, giver, items or slot".into());
        };
        for d in dispatches
            .iter()
            .filter(|d| d.event == DispatchEvent::Given)
        {
            b.call_fn(
                &dispatch_name(&frames[d.component], &d.event),
                vec![
                    l(handle),
                    l(target.0),
                    l(target.1),
                    l(by.0),
                    l(by.1),
                    l(item.0),
                    l(item.1),
                    l(count),
                    l(section.0),
                    l(section.1),
                    l(index),
                ],
                &[],
            );
        }
        Ok(())
    }

    /// An `EntityEvent::PickedUp` record at `p`: the picker (whose components hear
    /// it), the drop (skipped), the item's key and the count; each component's
    /// `picked_up` dispatch run on the picker [rung 13, spec 1.9].
    #[allow(clippy::too_many_arguments)]
    fn picked_up_event(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
        skips: &mut Skips<'_>,
    ) -> Result<(), String> {
        let (mut picker, mut item, mut count) = (None, None, None);
        for f in fields {
            match (f.name.as_str(), &f.ty) {
                ("picker", STy::Ref(r)) => {
                    let mut pair = (None, None);
                    for rf in self.bundle.schemas.fields(r)? {
                        match (rf.name.as_str(), &rf.ty) {
                            ("entity", STy::Prim(Prim::U64)) => pair.0 = Some(read_varint(b, p)),
                            ("id", STy::Prim(Prim::U64)) => pair.1 = Some(read_varint(b, p)),
                            _ => skips.skip(b, &rf.ty, p),
                        }
                    }
                    picker = Some((
                        pair.0.ok_or("an entity reference without its handle")?,
                        pair.1.ok_or("an entity reference without its id")?,
                    ));
                }
                ("item", _) => {
                    let n = read_varint32(b, p);
                    let at = b.set(ValTy::I32, Expr::Op(l(p)));
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
                    item = Some((at, n));
                }
                ("count", _) => count = Some(read_varint32(b, p)),
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let (Some(picker), Some(item), Some(count)) = (picker, item, count) else {
            return Err("a pickup's event lacks its picker, item or count".into());
        };
        for d in dispatches
            .iter()
            .filter(|d| d.event == DispatchEvent::PickedUp)
        {
            b.call_fn(
                &dispatch_name(&frames[d.component], &d.event),
                vec![
                    l(handle),
                    l(picker.0),
                    l(picker.1),
                    i64c(0),
                    i64c(0),
                    l(item.0),
                    l(item.1),
                    l(count),
                ],
                &[],
            );
        }
        Ok(())
    }

    /// An `EntityEvent::Died`, `DamageApplied` or `HealApplied` record at `p`
    /// [base-lib-2]: the entity it happened to (whose components hear it), the
    /// other entity (`killer`, `attacker`, `healer`: an `Entity?`, its tag, handle and
    /// lasting id), the amount and the resource left (`f32`s, as `float`s); the rest
    /// skipped. Each component's dispatch of `vitals.<event>` run on the entity, with
    /// the amount, the other and what is left (a death's amount and left are 0).
    #[allow(clippy::too_many_arguments)]
    fn vital_event(
        &self,
        b: &mut FnBuilder,
        vital: Vital,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
        skips: &mut Skips<'_>,
    ) -> Result<(), String> {
        let read_ref =
            |b: &mut FnBuilder, r: &str, skips: &mut Skips<'_>| -> Result<(Local, Local), String> {
                let mut pair = (None, None);
                for rf in self.bundle.schemas.fields(r)? {
                    match (rf.name.as_str(), &rf.ty) {
                        ("entity", STy::Prim(Prim::U64)) => pair.0 = Some(read_varint(b, p)),
                        ("id", STy::Prim(Prim::U64)) => pair.1 = Some(read_varint(b, p)),
                        _ => skips.skip(b, &rf.ty, p),
                    }
                }
                Ok((
                    pair.0.ok_or("an entity reference without its handle")?,
                    pair.1.ok_or("an entity reference without its id")?,
                ))
            };
        let f32_at = |b: &mut FnBuilder| -> Local {
            let bits = b.load(MemTy::I32, l(p), 0);
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(4)));
            b.set(
                ValTy::F64,
                Expr::Un(UnOp::F32BitsToF64, ValTy::I32, l(bits)),
            )
        };
        let mut subject = None;
        let mut other = None;
        let mut amount = None;
        let mut left = None;
        // A hit's region (its key's text and length) and whether it killed.
        let mut region = None;
        let mut killed = None;
        for f in fields {
            match (f.name.as_str(), &f.ty) {
                ("entity" | "target", STy::Ref(r)) => subject = Some(read_ref(b, r, skips)?),
                ("region", STy::Prim(Prim::String)) if vital == Vital::Hit => {
                    let len = read_varint32(b, p);
                    let at = b.set(ValTy::I32, Expr::Op(l(p)));
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(len)));
                    region = Some((at, len));
                }
                ("killed", STy::Prim(Prim::Bool)) if vital == Vital::Hit => {
                    let k = b.load(MemTy::U8, l(p), 0);
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
                    killed = Some(k);
                }
                ("killer" | "attacker" | "healer", STy::Option(inner)) => {
                    let STy::Ref(r) = inner.as_ref() else {
                        return Err(format!("`{}` is not an entity reference", f.name));
                    };
                    let tag = b.load(MemTy::U8, l(p), 0);
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
                    let h = b.set(ValTy::I64, Expr::Op(i64c(0)));
                    let id = b.set(ValTy::I64, Expr::Op(i64c(0)));
                    let mut failed = None;
                    b.if_(l(tag), |b| match read_ref(b, r, skips) {
                        Ok((x, y)) => {
                            b.assign(h, Expr::Op(l(x)));
                            b.assign(id, Expr::Op(l(y)));
                        }
                        Err(e) => failed = Some(e),
                    });
                    if let Some(e) = failed {
                        return Err(e);
                    }
                    other = Some((tag, h, id));
                }
                ("amount", STy::Prim(Prim::F32)) => amount = Some(f32_at(b)),
                ("resource_after", STy::Prim(Prim::F32)) => left = Some(f32_at(b)),
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let Some(subject) = subject else {
            return Err(format!("a `{}` event lacks its entity", vital.word()));
        };
        let Some(other) = other else {
            return Err(format!("a `{}` event lacks who did it", vital.word()));
        };
        if vital == Vital::Hit {
            let (Some(region), Some(killed)) = (region, killed) else {
                return Err("a hit's region event lacks its region or whether it killed".into());
            };
            for d in dispatches
                .iter()
                .filter(|d| d.event == DispatchEvent::Vital(vital))
            {
                b.call_fn(
                    &dispatch_name(&frames[d.component], &d.event),
                    vec![
                        l(handle),
                        l(subject.0),
                        l(subject.1),
                        i64c(0),
                        i64c(0),
                        l(region.0),
                        l(region.1),
                        l(other.0),
                        l(other.1),
                        l(other.2),
                        l(killed),
                    ],
                    &[],
                );
            }
            return Ok(());
        }
        let zero = |b: &mut FnBuilder| b.set(ValTy::F64, Expr::Op(Operand::F64(0f64.to_bits())));
        let amount = match amount {
            Some(a) => a,
            None if vital == Vital::Died => zero(b),
            None => return Err(format!("a `{}` event lacks its amount", vital.word())),
        };
        let left = match left {
            Some(a) => a,
            None if vital == Vital::Died => zero(b),
            None => return Err(format!("a `{}` event lacks what is left", vital.word())),
        };
        for d in dispatches
            .iter()
            .filter(|d| d.event == DispatchEvent::Vital(vital))
        {
            b.call_fn(
                &dispatch_name(&frames[d.component], &d.event),
                vec![
                    l(handle),
                    l(subject.0),
                    l(subject.1),
                    i64c(0),
                    i64c(0),
                    l(amount),
                    l(other.0),
                    l(other.1),
                    l(other.2),
                    l(left),
                ],
                &[],
            );
        }
        Ok(())
    }

    /// An `EntityEvent::ActivityChanged` or `TargetChanged` record at `p` [H6;
    /// creatures-1]: the agent (whose components hear it), then `from` and `to`:
    /// each an `option<string>` key (an `Activity?`: its tag, where its text is
    /// and how long) or an `option<EntityRef>` (an `Entity?`: its tag, handle and
    /// lasting id); the rest skipped. Each component's dispatch of `event` run on
    /// the agent.
    #[allow(clippy::too_many_arguments)]
    fn brain_changed_event(
        &self,
        b: &mut FnBuilder,
        event: &DispatchEvent,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
        skips: &mut Skips<'_>,
    ) -> Result<(), String> {
        let read_ref =
            |b: &mut FnBuilder, r: &str, skips: &mut Skips<'_>| -> Result<(Local, Local), String> {
                let mut pair = (None, None);
                for rf in self.bundle.schemas.fields(r)? {
                    match (rf.name.as_str(), &rf.ty) {
                        ("entity", STy::Prim(Prim::U64)) => pair.0 = Some(read_varint(b, p)),
                        ("id", STy::Prim(Prim::U64)) => pair.1 = Some(read_varint(b, p)),
                        _ => skips.skip(b, &rf.ty, p),
                    }
                }
                Ok((
                    pair.0.ok_or("an entity reference without its handle")?,
                    pair.1.ok_or("an entity reference without its id")?,
                ))
            };
        let mut agent = None;
        let mut values: Vec<Operand> = Vec::new();
        for f in fields {
            match (f.name.as_str(), &f.ty) {
                ("agent", STy::Ref(r)) => agent = Some(read_ref(b, r, skips)?),
                ("from" | "to", STy::Option(inner)) => {
                    let tag = b.load(MemTy::U8, l(p), 0);
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
                    match inner.as_ref() {
                        STy::Ref(r) => {
                            let h = b.set(ValTy::I64, Expr::Op(i64c(0)));
                            let id = b.set(ValTy::I64, Expr::Op(i64c(0)));
                            let mut failed = None;
                            b.if_(l(tag), |b| match read_ref(b, r, skips) {
                                Ok((x, y)) => {
                                    b.assign(h, Expr::Op(l(x)));
                                    b.assign(id, Expr::Op(l(y)));
                                }
                                Err(e) => failed = Some(e),
                            });
                            if let Some(e) = failed {
                                return Err(e);
                            }
                            values.extend([l(tag), l(h), l(id)]);
                        }
                        _ => {
                            let at = b.set(ValTy::I32, Expr::Op(i32c(0)));
                            let n = b.set(ValTy::I32, Expr::Op(i32c(0)));
                            b.if_(l(tag), |b| {
                                let len = read_varint32(b, p);
                                b.assign(at, Expr::Op(l(p)));
                                b.assign(n, Expr::Op(l(len)));
                                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(len)));
                            });
                            values.extend([l(tag), l(at), l(n)]);
                        }
                    }
                }
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let Some(agent) = agent else {
            return Err("a brain's change lacks its agent".into());
        };
        if values.len() != 6 {
            return Err("a brain's change lacks its `from` or `to`".into());
        }
        for d in dispatches.iter().filter(|d| &d.event == event) {
            let mut args = vec![l(handle), l(agent.0), l(agent.1), i64c(0), i64c(0)];
            args.extend(values.iter().cloned());
            b.call_fn(&dispatch_name(&frames[d.component], &d.event), args, &[]);
        }
        Ok(())
    }

    /// An `EntityEvent::Crafted` record at `p`: the crafter (whose components hear
    /// it), the item's key and the count; the recipe skipped. Each component's
    /// `crafted` dispatch run on the crafter, as a pickup's is [base-lib-4, E16].
    #[allow(clippy::too_many_arguments)]
    fn crafted_event(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
        skips: &mut Skips<'_>,
    ) -> Result<(), String> {
        let (mut crafter, mut item, mut count) = (None, None, None);
        for f in fields {
            match (f.name.as_str(), &f.ty) {
                ("crafter", STy::Ref(r)) => crafter = Some(self.entity_ref(b, r, p, skips)?),
                ("item", _) => {
                    let n = read_varint32(b, p);
                    let at = b.set(ValTy::I32, Expr::Op(l(p)));
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
                    item = Some((at, n));
                }
                ("count", _) => count = Some(read_varint32(b, p)),
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let (Some(crafter), Some(item), Some(count)) = (crafter, item, count) else {
            return Err("a craft's event lacks its crafter, item or count".into());
        };
        for d in dispatches
            .iter()
            .filter(|d| d.event == DispatchEvent::Crafted)
        {
            b.call_fn(
                &dispatch_name(&frames[d.component], &d.event),
                vec![
                    l(handle),
                    l(crafter.0),
                    l(crafter.1),
                    i64c(0),
                    i64c(0),
                    l(item.0),
                    l(item.1),
                    l(count),
                ],
                &[],
            );
        }
        Ok(())
    }

    /// An `EntityEvent::BlockPlaced` or `BlockBroken` record at `p`: the body whose
    /// edit it was (whose components hear it) and the block's value, named by its
    /// type's key ([`crate::blocks::BLOCK_KEY`]); the space and the cell skipped.
    /// Each component's dispatch of `event` run on the body [base-lib-4, E16].
    #[allow(clippy::too_many_arguments)]
    fn block_event(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
        skips: &mut Skips<'_>,
        event: &DispatchEvent,
    ) -> Result<(), String> {
        let (mut by, mut value) = (None, None);
        for f in fields {
            match (f.name.as_str(), &f.ty) {
                ("by", STy::Ref(r)) => by = Some(self.entity_ref(b, r, p, skips)?),
                ("block", _) => value = Some(read_varint32(b, p)),
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let (Some(by), Some(value)) = (by, value) else {
            return Err("a block's event lacks the body or the block".into());
        };
        let key = b.call_fn(
            crate::blocks::BLOCK_KEY,
            vec![l(value)],
            &[ValTy::I32, ValTy::I32],
        );
        for d in dispatches.iter().filter(|d| d.event == *event) {
            b.call_fn(
                &dispatch_name(&frames[d.component], &d.event),
                vec![
                    l(handle),
                    l(by.0),
                    l(by.1),
                    i64c(0),
                    i64c(0),
                    l(key[0]),
                    l(key[1]),
                    i32c(0),
                ],
                &[],
            );
        }
        Ok(())
    }

    /// An `EntityRef` record at `p`: its handle and lasting id.
    fn entity_ref(
        &self,
        b: &mut FnBuilder,
        r: &str,
        p: Local,
        skips: &mut Skips<'_>,
    ) -> Result<(Local, Local), String> {
        let mut pair = (None, None);
        for rf in self.bundle.schemas.fields(r)? {
            match (rf.name.as_str(), &rf.ty) {
                ("entity", STy::Prim(Prim::U64)) => pair.0 = Some(read_varint(b, p)),
                ("id", STy::Prim(Prim::U64)) => pair.1 = Some(read_varint(b, p)),
                _ => skips.skip(b, &rf.ty, p),
            }
        }
        Ok((
            pair.0.ok_or("an entity reference without its handle")?,
            pair.1.ok_or("an entity reference without its id")?,
        ))
    }

    /// An `EntityEvent::ZoneEntered` or `ZoneLeft` record at `p`: the entity that
    /// moved (whose components hear it), the volume (skipped) and the volume's
    /// archetype key, `none` when it has none. Each component's dispatch of `event`
    /// run on the entity that moved, as a kill's is on the killer [item 657].
    #[allow(clippy::too_many_arguments)]
    fn zone_event(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
        skips: &mut Skips<'_>,
        event: &DispatchEvent,
    ) -> Result<(), String> {
        let (mut who, mut kind) = (None, None);
        for f in fields {
            match (f.name.as_str(), &f.ty) {
                ("who", STy::Ref(r)) => who = Some(self.entity_ref(b, r, p, skips)?),
                // `Option<String>`: a tag, then the key's length and bytes.
                ("archetype", STy::Option(_)) => {
                    let tag = b.load(MemTy::U8, l(p), 0);
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
                    let at = b.set(ValTy::I32, Expr::Op(i32c(0)));
                    let n = b.set(ValTy::I32, Expr::Op(i32c(0)));
                    b.if_(l(tag), |b| {
                        let len = read_varint32(b, p);
                        b.assign(at, Expr::Op(l(p)));
                        b.assign(n, Expr::Op(l(len)));
                        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(len)));
                    });
                    kind = Some((tag, at, n));
                }
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let (Some(who), Some(kind)) = (who, kind) else {
            return Err("a zone's event lacks the entity that moved or the zone's kind".into());
        };
        for d in dispatches.iter().filter(|d| d.event == *event) {
            b.call_fn(
                &dispatch_name(&frames[d.component], &d.event),
                vec![
                    l(handle),
                    l(who.0),
                    l(who.1),
                    i64c(0),
                    i64c(0),
                    l(kind.0),
                    l(kind.1),
                    l(kind.2),
                ],
                &[],
            );
        }
        Ok(())
    }

    /// An `EntityEvent::Killed` record at `p`: the killer (whose components hear
    /// it), the victim (skipped) and the victim's archetype key, `none` when it has
    /// none; the rest skipped. Each component's `killed` dispatch run on the killer
    /// (E3) [rung 13, spec 1.9].
    #[allow(clippy::too_many_arguments)]
    fn killed_event(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
        skips: &mut Skips<'_>,
    ) -> Result<(), String> {
        let (mut killer, mut kind) = (None, None);
        for f in fields {
            match (f.name.as_str(), &f.ty) {
                ("killer", STy::Ref(r)) => {
                    let mut pair = (None, None);
                    for rf in self.bundle.schemas.fields(r)? {
                        match (rf.name.as_str(), &rf.ty) {
                            ("entity", STy::Prim(Prim::U64)) => pair.0 = Some(read_varint(b, p)),
                            ("id", STy::Prim(Prim::U64)) => pair.1 = Some(read_varint(b, p)),
                            _ => skips.skip(b, &rf.ty, p),
                        }
                    }
                    killer = Some((
                        pair.0.ok_or("an entity reference without its handle")?,
                        pair.1.ok_or("an entity reference without its id")?,
                    ));
                }
                // `Option<String>`: a tag, then the key's length and bytes.
                ("archetype", STy::Option(_)) => {
                    let tag = b.load(MemTy::U8, l(p), 0);
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
                    let at = b.set(ValTy::I32, Expr::Op(i32c(0)));
                    let n = b.set(ValTy::I32, Expr::Op(i32c(0)));
                    b.if_(l(tag), |b| {
                        let len = read_varint32(b, p);
                        b.assign(at, Expr::Op(l(p)));
                        b.assign(n, Expr::Op(l(len)));
                        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(len)));
                    });
                    kind = Some((tag, at, n));
                }
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let (Some(killer), Some(kind)) = (killer, kind) else {
            return Err("a kill's event lacks its killer or the victim's kind".into());
        };
        for d in dispatches
            .iter()
            .filter(|d| d.event == DispatchEvent::Killed)
        {
            b.call_fn(
                &dispatch_name(&frames[d.component], &d.event),
                vec![
                    l(handle),
                    l(killer.0),
                    l(killer.1),
                    i64c(0),
                    i64c(0),
                    l(kind.0),
                    l(kind.1),
                    l(kind.2),
                ],
                &[],
            );
        }
        Ok(())
    }

    /// `EntityEvent::SettingsChanged`: the entity, the settings part whose fields
    /// changed (`<mod>:<component>--settings`), which fields, and why. Heard by
    /// the component whose settings they are, with `why` as a `SettingsChange`:
    /// an edit is `edited`, a reset `reset`, a changed definition's base values or
    /// a restored value settled to its rules `new_default`, a reference cleared
    /// with its target `cleared` [dec:71-76].
    #[allow(clippy::too_many_arguments)]
    fn settings_changed_event(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
        keys: &[(usize, Operand, i32)],
        skips: &mut Skips<'_>,
    ) -> Result<(), String> {
        let (mut entity, mut key, mut why) = (None, None, None);
        for f in fields {
            match (f.name.as_str(), &f.ty) {
                ("entity", STy::Ref(r)) => {
                    let mut pair = (None, None);
                    for rf in self.bundle.schemas.fields(r)? {
                        match (rf.name.as_str(), &rf.ty) {
                            ("entity", STy::Prim(Prim::U64)) => pair.0 = Some(read_varint(b, p)),
                            ("id", STy::Prim(Prim::U64)) => pair.1 = Some(read_varint(b, p)),
                            _ => skips.skip(b, &rf.ty, p),
                        }
                    }
                    entity = Some((
                        pair.0.ok_or("an entity reference without its handle")?,
                        pair.1.ok_or("an entity reference without its id")?,
                    ));
                }
                ("component", STy::Prim(Prim::String)) => {
                    let len = read_varint32(b, p);
                    let at = b.set(ValTy::I32, Expr::Op(l(p)));
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(len)));
                    key = Some((at, len));
                }
                ("cause", _) => {
                    let cause = read_varint32(b, p);
                    // Edit 0, Reset 1, BaseChanged 2, ReferenceCleared 3, Settled 4.
                    let w = b.set(ValTy::I32, Expr::Op(l(cause)));
                    let cleared = b.bin32(BinOp::Eq, l(cause), i32c(3));
                    let settled = b.bin32(BinOp::GeS, l(cause), i32c(4));
                    b.if_(l(settled), |b| b.assign(w, Expr::Op(i32c(2))));
                    b.if_(l(cleared), |b| b.assign(w, Expr::Op(i32c(3))));
                    why = Some(w);
                }
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let (Some(entity), Some(key), Some(why)) = (entity, key, why) else {
            return Err("a settings change lacks its entity, its component or its cause".into());
        };
        for d in dispatches
            .iter()
            .filter(|d| d.event == DispatchEvent::SettingsChanged)
        {
            let Some((_, data, len)) = keys.iter().find(|k| k.0 == d.component) else {
                continue;
            };
            let same = b.call_fn(
                patina_ir::runtime::STR_EQ,
                vec![l(key.0), l(key.1), data.clone(), i32c(*len)],
                &[ValTy::I32],
            )[0];
            b.if_(l(same), |b| {
                b.call_fn(
                    &dispatch_name(&frames[d.component], &d.event),
                    vec![
                        l(handle),
                        l(entity.0),
                        l(entity.1),
                        i64c(0),
                        i64c(0),
                        l(why),
                        i32c(0),
                        i32c(0),
                    ],
                    &[],
                );
            });
        }
        Ok(())
    }

    /// [`GIVEN_LIFT`]: the stack a gift put in a slot of the receiver's own
    /// container, lifted into the run (`amounts.lift`): it is the handler's to
    /// hand on, and a run that fails puts it back [H6].
    fn given_lift(&self, m: &mut Module) -> Result<Function, String> {
        let mut b = FnBuilder::new(
            GIVEN_LIFT,
            vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32, ValTy::I32],
            vec![ValTy::I32],
        );
        let (h, id, sp, sl, index) = (b.param(0), b.param(1), b.param(2), b.param(3), b.param(4));
        let room = b.bin32(BinOp::Add, l(sl), i32c(48));
        let buf = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(room), i32c(1)],
            &[ValTy::I32],
        )[0];
        let q = b.set(ValTy::I32, Expr::Op(l(buf)));
        let w = |b: &mut FnBuilder, v: Operand| {
            let next = b.call_fn(codec::VARINT_WRITE, vec![l(q), v], &[ValTy::I32])[0];
            b.assign(q, Expr::Op(l(next)));
        };
        // `SlotRefWire`: the entity's root container, the section by name, the
        // slot by its index.
        w(&mut b, i64c(0));
        w(&mut b, l(h));
        w(&mut b, l(id));
        b.store(MemTy::U8, l(q), 0, i32c(0));
        b.store(MemTy::U8, l(q), 1, i32c(0));
        b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(2)));
        let sl64 = b.un(UnOp::ExtendU, ValTy::I32, l(sl));
        w(&mut b, l(sl64));
        b.emit(Inst::Copy {
            dst: l(q),
            src: l(sp),
            len: l(sl),
        });
        b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), l(sl)));
        w(&mut b, i64c(0));
        let ix64 = b.un(UnOp::ExtendU, ValTy::I32, l(index));
        w(&mut b, l(ix64));
        let len = b.bin32(BinOp::Sub, l(q), l(buf));
        // The engine names what refused it after these words: a node the mod's
        // `uses` lacks (`item.edit`), or the container's access list.
        let words = crate::glue_ext::CallWords {
            not_permitted: Some("the mod may not take what the creature was given"),
            ..crate::glue_ext::CallWords::default()
        };
        let held = self.amount_call_with(
            m,
            &mut b,
            "lift",
            vec![l(buf), l(len), i32c(0), i32c(0)],
            crate::glue_ext::Gives::Held,
            false,
            &words,
        )?[0];
        b.ret(vec![l(held)]);
        Ok(b.finish())
    }

    /// An entity event about one entity and nothing else: `PathDone { follower,
    /// path, kind }` when its kind is `kind` (to each component that hears an
    /// arrival). `who` names the field the entity is in.
    #[allow(clippy::too_many_arguments)]
    fn entity_alone(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        who: &str,
        kind: Option<u32>,
        p: Local,
        handle: Local,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
        skips: &mut Skips<'_>,
    ) -> Result<(), String> {
        let mut entity = None;
        let mut said = None;
        for f in fields {
            match (f.name.as_str(), &f.ty) {
                (name, STy::Ref(r)) if name == who => {
                    let mut pair = (None, None);
                    for rf in self.bundle.schemas.fields(r)? {
                        match (rf.name.as_str(), &rf.ty) {
                            ("entity", STy::Prim(Prim::U64)) => pair.0 = Some(read_varint(b, p)),
                            ("id", STy::Prim(Prim::U64)) => pair.1 = Some(read_varint(b, p)),
                            _ => skips.skip(b, &rf.ty, p),
                        }
                    }
                    entity = Some((
                        pair.0.ok_or("an entity reference without its handle")?,
                        pair.1.ok_or("an entity reference without its id")?,
                    ));
                }
                ("kind", STy::Ref(_)) if kind.is_some() => said = Some(read_varint32(b, p)),
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let Some(entity) = entity else {
            return Err(format!("an entity event lacks its `{who}`"));
        };
        let fires = match (kind, said) {
            (Some(k), Some(said)) => b.bin32(BinOp::Eq, l(said), i32c(k as i32)),
            (Some(_), None) => return Err("an entity event lacks its kind".into()),
            (None, _) => b.set(ValTy::I32, Expr::Op(i32c(1))),
        };
        b.if_(l(fires), |b| {
            for d in dispatches
                .iter()
                .filter(|d| d.event == DispatchEvent::Arrived)
            {
                b.call_fn(
                    &dispatch_name(&frames[d.component], &d.event),
                    vec![l(handle), l(entity.0), l(entity.1), i64c(0), i64c(0)],
                    &[],
                );
            }
        });
        Ok(())
    }

    /// A `ScriptEvent { entity, id, key, args, public }`: to every component that
    /// handles the event of that key, on that entity. With `summed`, a
    /// `ScriptEventSummed` (its `sum` and `raises` too): while its handlers run,
    /// the global holds where the total is, which the summed value takes [E4].
    #[allow(clippy::too_many_arguments)]
    fn script_event(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
        skips: &mut Skips<'_>,
        keys: &[(String, patina_ir::DataId)],
        summed: Option<patina_ir::GlobalId>,
    ) -> Result<(), String> {
        let (mut entity, mut id, mut key, mut total) = (None, None, None, None);
        // The event's values, as their bytes: where they are and how many. Read
        // only in a mod with a handler that is given some.
        let wanted = dispatches.iter().any(|d| {
            d.event.key().is_some()
                && [d.player, d.other]
                    .iter()
                    .flatten()
                    .any(|(h, _)| !h.params.is_empty())
        });
        let mut values = None;
        for f in fields {
            match f.name.as_str() {
                "entity" => entity = Some(read_varint(b, p)),
                "id" => id = Some(read_varint(b, p)),
                "key" => {
                    let n = read_varint32(b, p);
                    let at = b.set(ValTy::I32, Expr::Op(l(p)));
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
                    key = Some((at, n));
                }
                "args" if wanted => {
                    let n = read_varint32(b, p);
                    let at = b.set(ValTy::I32, Expr::Op(l(p)));
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
                    values = Some((at, n));
                }
                // The total, an `i64` (a zigzag varint), kept where the handlers'
                // decoding finds it.
                "sum" if summed.is_some() => {
                    let u = read_varint(b, p);
                    let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
                    let low = b.bin64(BinOp::And, l(u), i64c(1));
                    let mask = b.bin64(BinOp::Sub, i64c(0), l(low));
                    let v = b.bin64(BinOp::Xor, l(half), l(mask));
                    let cell = b.call_fn(runtime::ALLOC, vec![i32c(8), i32c(8)], &[ValTy::I32])[0];
                    b.store(MemTy::I64, l(cell), 0, l(v));
                    total = Some(cell);
                }
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let total = match (summed, total) {
            (Some(g), Some(cell)) => Some((g, cell)),
            (Some(_), None) => {
                return Err("`HostEvent::ScriptEventSummed` lacks its sum".into());
            }
            _ => None,
        };
        // A dispatch takes them where another event's other entity goes.
        let (vp, vn) = match values {
            Some((at, n)) => (
                l(b.un(UnOp::ExtendU, ValTy::I32, l(at))),
                l(b.un(UnOp::ExtendU, ValTy::I32, l(n))),
            ),
            None => (i64c(0), i64c(0)),
        };
        let (Some(entity), Some(id), Some((kp, kn))) = (entity, id, key) else {
            return Err("`HostEvent::ScriptEvent` lacks its entity, id or key".into());
        };
        if let Some((g, cell)) = total {
            b.emit(Inst::SetGlobal(g, l(cell)));
        }
        for d in dispatches {
            let Some(full) = d.event.key() else {
                continue;
            };
            // Only an event whose value's case sums is raised summed.
            if total.is_some() && !self.summed_keys.contains(full) {
                continue;
            }
            let Some((_, data)) = keys.iter().find(|(k, _)| k == full) else {
                continue;
            };
            let data = *data;
            let same = b.call_fn(
                runtime::STR_EQ,
                vec![l(kp), l(kn), Operand::Data(data), i32c(full.len() as i32)],
                &[ValTy::I32],
            );
            b.if_(l(same[0]), |b| {
                b.call_fn(
                    &dispatch_name(&frames[d.component], &d.event),
                    vec![l(handle), l(entity), l(id), vp.clone(), vn.clone()],
                    &[],
                );
            });
        }
        if let Some((g, _)) = total {
            b.emit(Inst::SetGlobal(g, i32c(0)));
        }
        Ok(())
    }

    /// A `HostEvent::ComponentCatchUps { component, calls: [{ entity, id, away,
    /// missed: [(timer, runs)] }] }` record [B5; catchup-countdown]: each call is
    /// its own part, run in a nested run of its own and marked handled when that
    /// commits, through the dispatch of the component the record names; `missed` is
    /// the runs of the component's one timer, matched by its id, and `away` is in
    /// seconds.
    #[allow(clippy::too_many_arguments)]
    fn catch_up_record(
        &self,
        b: &mut FnBuilder,
        p: Local,
        handle: Local,
        begin: &patina_ir::Callee,
        commit: &patina_ir::Callee,
        parts: &patina_ir::Callee,
        rate: &patina_ir::Callee,
        catch_ups: &[(&UseDispatch<'_>, u64, Option<u32>)],
        frames: &[Frame<'_>],
    ) {
        let component = read_varint(b, p);
        let calls = read_varint32(b, p);
        let per_second = b.call(rate.clone(), vec![], &[ValTy::I32])[0];
        let per_second = b.un(UnOp::ExtendU, ValTy::I32, l(per_second));
        let per_second = b.un(UnOp::I64ToF64, ValTy::I64, l(per_second));
        let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
        crate::blocks::part_runs_open(b, commit, Some(parts));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(j), l(calls));
            b.emit(Inst::BrIf(l(done), 1));
            b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
            b.call(begin.clone(), vec![], &[ValTy::I32]);
            let entity = read_varint(b, p);
            let id = read_varint(b, p);
            let away = read_varint(b, p);
            let timers = read_varint32(b, p);
            // Each timer's missed runs, kept until the component is known.
            let at = b.set(ValTy::I32, Expr::Op(l(p)));
            let t = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeS, l(t), l(timers));
                b.emit(Inst::BrIf(l(done), 1));
                b.assign(t, Expr::Bin(BinOp::Add, ValTy::I32, l(t), i32c(1)));
                read_varint32(b, p);
                read_varint(b, p);
                b.emit(Inst::Br(0));
            });
            let ticks = b.un(UnOp::I64ToF64, ValTy::I64, l(away));
            let secs = b.set(
                ValTy::F64,
                Expr::Bin(BinOp::DivS, ValTy::F64, l(ticks), l(per_second)),
            );
            for (d, type_id, timer) in catch_ups {
                let this = b.bin64(BinOp::Eq, l(component), i64c(*type_id as i64));
                b.if_(l(this), |b| {
                    // Its own timer's missed runs, by the timer's id.
                    let missed = b.set(ValTy::I64, Expr::Op(i64c(0)));
                    if let Some(own) = timer {
                        let q = b.set(ValTy::I32, Expr::Op(l(at)));
                        let t = b.set(ValTy::I32, Expr::Op(i32c(0)));
                        b.loop_(|b| {
                            let done = b.bin32(BinOp::GeS, l(t), l(timers));
                            b.emit(Inst::BrIf(l(done), 1));
                            b.assign(t, Expr::Bin(BinOp::Add, ValTy::I32, l(t), i32c(1)));
                            let tid = read_varint32(b, q);
                            let runs = read_varint(b, q);
                            let mine = b.bin32(BinOp::Eq, l(tid), i32c(*own as i32));
                            b.if_(l(mine), |b| b.assign(missed, Expr::Op(l(runs))));
                            b.emit(Inst::Br(0));
                        });
                    }
                    b.call_fn(
                        &dispatch_name(&frames[d.component], &d.event),
                        vec![
                            l(handle),
                            l(entity),
                            l(id),
                            i64c(0),
                            i64c(0),
                            l(missed),
                            l(secs),
                        ],
                        &[],
                    );
                });
            }
            crate::blocks::part_run_close(b, commit, Some(parts), j);
            b.emit(Inst::Br(0));
        });
        b.call(begin.clone(), vec![], &[ValTy::I32]);
    }

    /// A trait's event (`HostEvent::TraitEvent`: `entity`, `id`, `key`,
    /// `component`, `args`) to the dispatch of each component that hears its key,
    /// handed the entity and its component that offers the trait, from which the
    /// handler's thing is made, and the bytes of the values the event carries
    /// [crossmod-1 E1; trait events, 2026-12-04].
    #[allow(clippy::too_many_arguments)]
    fn trait_event(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
        skips: &mut Skips<'_>,
        keys: &[(String, patina_ir::DataId)],
    ) -> Result<(), String> {
        let (mut entity, mut id, mut key, mut component) = (None, None, None, None);
        let mut values = None;
        for f in fields {
            match f.name.as_str() {
                "entity" => entity = Some(read_varint(b, p)),
                "id" => id = Some(read_varint(b, p)),
                "component" => component = Some(read_varint(b, p)),
                "key" => {
                    let n = read_varint32(b, p);
                    let at = b.set(ValTy::I32, Expr::Op(l(p)));
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
                    key = Some((at, n));
                }
                "args" => {
                    let n = read_varint32(b, p);
                    let at = b.set(ValTy::I32, Expr::Op(l(p)));
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
                    values = Some((at, n));
                }
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let (vp, vn) = match values {
            Some((at, n)) => (
                l(b.un(UnOp::ExtendU, ValTy::I32, l(at))),
                l(b.un(UnOp::ExtendU, ValTy::I32, l(n))),
            ),
            None => (i64c(0), i64c(0)),
        };
        let (Some(entity), Some(id), Some((kp, kn)), Some(component)) =
            (entity, id, key, component)
        else {
            return Err("`HostEvent::TraitEvent` lacks its entity, id, key or component".into());
        };
        for d in dispatches {
            let DispatchEvent::Trait(full) = &d.event else {
                continue;
            };
            let Some((_, data)) = keys.iter().find(|(k, _)| k == full) else {
                continue;
            };
            let same = b.call_fn(
                runtime::STR_EQ,
                vec![l(kp), l(kn), Operand::Data(*data), i32c(full.len() as i32)],
                &[ValTy::I32],
            );
            b.if_(l(same[0]), |b| {
                b.call_fn(
                    &dispatch_name(&frames[d.component], &d.event),
                    vec![
                        l(handle),
                        l(entity),
                        l(id),
                        l(component),
                        i64c(0),
                        vp.clone(),
                        vn.clone(),
                    ],
                    &[],
                );
            });
        }
        Ok(())
    }

    /// Store a member's starting value into its frame slot: the cells
    /// [`crate::start::cells`] gives, one every eight bytes. A value with no rule
    /// is a build error.
    pub(crate) fn store_start(
        b: &mut FnBuilder,
        m: &mut Module,
        frame: Local,
        offset: u32,
        ty: Ty,
        c: &Const,
        text: Option<&patina_ir::text::TextForm>,
    ) -> Result<(), String> {
        use crate::start::Cell;
        use patina_ir::frame::{SLOT, Stored};
        // In the cell format (a struct, an optional) text takes two cells, where
        // its bytes are and how many, as the part's decoder leaves it; alone in its
        // slot, both share the one.
        let in_cells = matches!(patina_ir::frame::stored(ty), Stored::Cells(_));
        let mut k = 0u32;
        for cell in crate::start::cells(ty, c, text)? {
            let at = offset + SLOT * k;
            k += 1;
            match cell {
                Cell::I32(n) => b.store(MemTy::I32, l(frame), at, i32c(n)),
                Cell::I64(n) => b.store(MemTy::I64, l(frame), at, i64c(n)),
                Cell::F64(bits) => b.store(MemTy::F64, l(frame), at, Operand::F64(bits)),
                Cell::Text(s) => {
                    let n = s.len() as i32;
                    let d = m.data(s);
                    b.store(MemTy::I32, l(frame), at, Operand::Data(d));
                    if in_cells {
                        b.store(MemTy::I32, l(frame), at + SLOT, i32c(n));
                        k += 1;
                    } else {
                        b.store(MemTy::I32, l(frame), at + 4, i32c(n));
                    }
                }
                // A list setting's declared items, built in this run's memory as a
                // list's rows are: each item's flat values eight bytes apart, a
                // text's pointer and length in two of them. The slot holds where
                // they are and how many [T3].
                Cell::List { stride, items } => {
                    let size = (stride as usize * items.len()).max(8) as i32;
                    let rows = b.call_fn(
                        patina_ir::runtime::ALLOC,
                        vec![i32c(size), i32c(8)],
                        &[ValTy::I32],
                    )[0];
                    for (j, item) in items.iter().enumerate() {
                        let mut row_at = j as u32 * stride;
                        for cell in item {
                            match cell {
                                Cell::I32(n) => b.store(MemTy::I32, l(rows), row_at, i32c(*n)),
                                Cell::I64(n) => b.store(MemTy::I64, l(rows), row_at, i64c(*n)),
                                Cell::F64(bits) => {
                                    b.store(MemTy::F64, l(rows), row_at, Operand::F64(*bits))
                                }
                                Cell::Text(s) => {
                                    let d = m.data(s.clone());
                                    b.store(MemTy::I32, l(rows), row_at, Operand::Data(d));
                                    row_at += patina_ir::frame::SLOT;
                                    b.store(MemTy::I32, l(rows), row_at, i32c(s.len() as i32));
                                }
                                Cell::List { .. } => {
                                    return Err(
                                        "a list setting holds a list (a compiler bug)".into()
                                    );
                                }
                            }
                            row_at += patina_ir::frame::SLOT;
                        }
                    }
                    b.store(MemTy::I32, l(frame), at, l(rows));
                    b.store(MemTy::I32, l(frame), at + 4, i32c(items.len() as i32));
                }
            }
        }
        Ok(())
    }

    /// The function that hears a placed thing's event for every entity that has the
    /// component ([`DispatchEvent::From`]): each is handed the event, with which
    /// thing raised it, and its handler leaves unless that is its own setting's.
    /// The entities are found as `world.all(Component)` finds them.
    pub fn dispatch_everywhere(&self, d: &UseDispatch<'_>, frames: &[Frame<'_>]) -> Function {
        let name = dispatch_name(&frames[d.component], &d.event);
        let mut b = FnBuilder::new(
            name.clone(),
            vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I64],
            vec![],
        );
        let (handle, raiser_id, values, len) = (b.param(0), b.param(2), b.param(3), b.param(4));
        let zero = Operand::F64(0f64.to_bits());
        let found = b.call_fn(
            &patina_ir::query_component_entry(&frames[d.component].component.name),
            vec![i32c(0), zero.clone(), zero.clone(), zero.clone(), zero],
            &[ValTy::I32, ValTy::I32],
        );
        let at = b.set(ValTy::I32, Expr::Op(l(found[0])));
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(found[1]));
            b.emit(Inst::BrIf(l(done), 1));
            let entity = b.load(MemTy::I64, l(at), 0);
            let id = b.load(MemTy::I64, l(at), 8);
            b.call_fn(
                &format!("{name}.at"),
                vec![l(handle), l(entity), l(id), l(values), l(len), l(raiser_id)],
                &[],
            );
            b.assign(
                at,
                Expr::Bin(
                    BinOp::Add,
                    ValTy::I32,
                    l(at),
                    i32c(patina_ir::ENTITY_BYTES as i32),
                ),
            );
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        b.ret(vec![]);
        b.finish()
    }

    /// [`emit_name`]: `(subject, public, values…)`. The values are written out as a
    /// call's are ([`crate::wire`]) and the event raised with them.
    pub fn emit_values_fn(
        &self,
        m: &mut Module,
        component: &UnitSig,
        event: &patina_sema::items::EventDecl,
    ) -> Function {
        let mut params = vec![ValTy::I64, ValTy::I32];
        for (_, ty) in &event.params {
            params.extend(patina_ir::lower::flat(*ty));
        }
        let mut b = FnBuilder::new(
            emit_name(&component.name, &event.name),
            params.clone(),
            vec![],
        );
        let locals: Vec<Local> = (2..params.len()).map(|i| b.param(i)).collect();
        // A list's or a map's bytes, a text's and a trait value's are known only
        // when it runs [X4 (b)].
        let mut texts = Vec::new();
        let mut fixed = 0;
        let mut k = 0;
        for (_, ty) in &event.params {
            fixed += crate::wire::sized(&mut b, *ty, &locals, &mut k, &mut texts);
        }
        let size = b.set(ValTy::I32, Expr::Op(i32c(fixed.max(1))));
        for text in texts {
            b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(text)));
        }
        let buf = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
        let q = b.set(ValTy::I32, Expr::Op(l(buf)));
        // A value whose case sums goes by a summed raise, its summed value apart
        // from the bytes [rung 13, E4]. A block's raise has no summed form.
        let summing = match component.is_block() {
            true => None,
            false => event
                .params
                .iter()
                .position(|(_, t)| self.sums_of(*t).is_some()),
        };
        let mut summed = None;
        let mut k = 0;
        for (i, (_, ty)) in event.params.iter().enumerate() {
            match self.sums_of(*ty).filter(|_| Some(i) == summing) {
                Some(sums) => {
                    summed = Some(crate::wire::encode_summed(
                        &mut b, *ty, &locals, &mut k, q, &sums,
                    ));
                }
                None => crate::wire::encode(&mut b, *ty, &locals, &mut k, q),
            }
        }
        let len = b.bin32(BinOp::Sub, l(q), l(buf));
        // A trait's event goes with the same bytes, heard by any mod that names
        // the trait [X3; trait events, 2026-12-04].
        if self
            .trait_raises
            .contains_key(&(component.name.clone(), event.name.clone()))
        {
            b.call_fn(
                &emit_trait_name(&component.name, &event.name),
                vec![l(b.param(0)), l(buf), l(len)],
                &[],
            );
        }
        let key = format!("{}.{}", crate::decls::snake(&component.name), event.name);
        let d = m.data(key.as_bytes().to_vec());
        // A block's is raised on its cell, the run's: the subject is no entity.
        if component.is_block() {
            b.call_fn(
                crate::blocks::EMIT_BLOCK,
                vec![
                    Operand::Data(d),
                    i32c(key.len() as i32),
                    l(b.param(1)),
                    l(buf),
                    l(len),
                ],
                &[],
            );
            b.ret(vec![]);
            return b.finish();
        }
        let args = vec![
            l(b.param(0)),
            Operand::Data(d),
            i32c(key.len() as i32),
            l(b.param(1)),
            l(buf),
            l(len),
        ];
        // A `sync` event goes to players' machines too, with the same values [C9].
        if event.synced.is_some() {
            b.call_fn(
                crate::glue_ext::EMIT_SYNC,
                vec![
                    l(b.param(0)),
                    Operand::Data(d),
                    i32c(key.len() as i32),
                    l(buf),
                    l(len),
                ],
                &[],
            );
        }
        match summed {
            Some((is, sum)) => {
                let plain = args.clone();
                b.if_else(
                    l(is),
                    |b| {
                        let mut args = args;
                        args.push(l(sum));
                        b.call_fn(crate::glue_ext::EMIT_SUMMED, args, &[]);
                    },
                    |b| {
                        b.call_fn(crate::glue_ext::EMIT_WITH, plain, &[]);
                    },
                );
            }
            None => {
                b.call_fn(crate::glue_ext::EMIT_WITH, args, &[]);
            }
        }
        b.ret(vec![]);
        b.finish()
    }

    /// Whether entity `who` has every component `with` names (their base parts).
    pub(crate) fn has_components(
        &self,
        b: &mut FnBuilder,
        frames: &[Frame<'_>],
        with: &[String],
        bundle: Operand,
        who: Local,
    ) -> Local {
        let ok = b.set(ValTy::I32, Expr::Op(i32c(1)));
        for name in with {
            let Some(c) = frames
                .iter()
                .position(|f| f.component.is_attached() && f.component.name == *name)
            else {
                continue;
            };
            let has = self.carries(b, frames, c, bundle.clone(), l(who));
            b.assign(ok, Expr::Bin(BinOp::And, ValTy::I32, l(ok), l(has)));
        }
        ok
    }

    /// `patina.dispatch.<Component>.<event>(bundle, target, target_id, other,
    /// other_id)`: one event of one component. The handler that fits runs (a
    /// player's goes to the handler for players when there is one, and a handler
    /// whose parameter says `with` runs only for an entity that has those
    /// components), in its own nested run, over the frames of every component the run
    /// reaches on the entity; the vars it changed are written back.
    pub fn dispatch(
        &self,
        m: &mut Module,
        d: &UseDispatch<'_>,
        frames: &[Frame<'_>],
    ) -> Result<Function, String> {
        let v = &self.resolved.version;
        let journal = format!("manifold:core/journal@{v}");
        let diag = format!("manifold:core/diagnostics@{v}");
        let (begin, _) = self.import(m, &journal, "begin")?;
        let (commit, _) = self.import(m, &journal, "commit")?;
        let (enter, _) = self.import(m, &diag, "enter")?;
        let (leave, _) = self.import(m, &diag, "leave")?;

        // A placed thing's event is heard on every entity that has the component:
        // this is the function for one of them, which is also told the raiser.
        let from = matches!(d.event, DispatchEvent::From(..));
        let given = d.event == DispatchEvent::Given;
        if given && m.function(GIVEN_LIFT).is_none() {
            let f = self.given_lift(m)?;
            m.functions.push(f);
        }
        let name = dispatch_name(&frames[d.component], &d.event);
        let picked = matches!(
            d.event,
            DispatchEvent::PickedUp
                | DispatchEvent::Killed
                | DispatchEvent::SettingsChanged
                | DispatchEvent::Crafted
                | DispatchEvent::BlockPlaced
                | DispatchEvent::BlockBroken
                | DispatchEvent::ZoneEntered
                | DispatchEvent::ZoneLeft
        );
        let mut b = if d.event == DispatchEvent::Vital(Vital::Hit) {
            // No other entity: the region (its key), who did it (an `Entity?`) and
            // whether it killed [P5; the owner's decision 6, 2026-12-04].
            let mut params = vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I64];
            params.extend([ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64, ValTy::I64]);
            params.push(ValTy::I32);
            FnBuilder::new(name, params, vec![])
        } else if matches!(d.event, DispatchEvent::Vital(_)) {
            // No other entity: the amount, who did it (an `Entity?`) and what is left
            // [base-lib-2].
            let mut params = vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I64];
            params.extend([ValTy::F64, ValTy::I32, ValTy::I64, ValTy::I64, ValTy::F64]);
            FnBuilder::new(name, params, vec![])
        } else if d.event == DispatchEvent::CatchUp {
            // No other entity: the runs its timer missed, and the time away in
            // seconds [B5; catchup-countdown].
            let mut params = vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I64];
            params.extend([ValTy::I64, ValTy::F64]);
            FnBuilder::new(name, params, vec![])
        } else if d.event == DispatchEvent::ActivityChanged {
            // No other entity; `from` and `to`, each an `Activity?`.
            let mut params = vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I64];
            params.extend([ValTy::I32; 6]);
            FnBuilder::new(name, params, vec![])
        } else if d.event == DispatchEvent::TargetChanged {
            // No other entity; `from` and `to`, each an `Entity?`.
            let mut params = vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I64];
            params.extend([ValTy::I32, ValTy::I64, ValTy::I64]);
            params.extend([ValTy::I32, ValTy::I64, ValTy::I64]);
            FnBuilder::new(name, params, vec![])
        } else if given {
            // The gift: its giver, then its items' key and count and where they
            // are (the section's name and the slot).
            let mut params = vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I64];
            params.extend([ValTy::I32; 6]);
            FnBuilder::new(name, params, vec![])
        } else if picked {
            // The pickup: no other entity; the item's key and the count. The kill:
            // the victim's kind, whether there is one and its key.
            let mut params = vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I64];
            params.extend([ValTy::I32; 3]);
            FnBuilder::new(name, params, vec![])
        } else if matches!(d.event, DispatchEvent::Trait(_)) {
            // The thing's entity and its offering component, then where the bytes
            // of the event's values are and how many [trait events, 2026-12-04].
            let mut params = vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I64];
            params.extend([ValTy::I64, ValTy::I64]);
            FnBuilder::new(name, params, vec![])
        } else if from {
            FnBuilder::new(
                format!("{name}.at"),
                vec![
                    ValTy::I32,
                    ValTy::I64,
                    ValTy::I64,
                    ValTy::I64,
                    ValTy::I64,
                    ValTy::I64,
                ],
                vec![],
            )
        } else {
            FnBuilder::new(
                name,
                vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I64],
                vec![],
            )
        };
        let (handle, target, target_id, user, user_id) =
            (b.param(0), b.param(1), b.param(2), b.param(3), b.param(4));
        let raiser = from.then(|| b.param(5));
        // Not ours, or something it needs is missing: nothing runs.
        for &c in &d.reach {
            let present = self.carries(&mut b, frames, c, l(handle), l(target));
            let absent = b.un(UnOp::Eqz, ValTy::I32, l(present));
            b.if_(l(absent), |b| b.ret(vec![]));
        }

        // A gift's handler that names its stack lifts it, inside its run.
        let gift: Option<(Vec<Operand>, Vec<Operand>)> = given.then(|| {
            let count = b.un(UnOp::ExtendU, ValTy::I32, l(b.param(7)));
            (
                vec![
                    l(target),
                    l(target_id),
                    l(b.param(8)),
                    l(b.param(9)),
                    l(b.param(10)),
                ],
                vec![l(b.param(5)), l(b.param(6)), l(count)],
            )
        });
        // A use, a touch or a gift is a run its user (the toucher, the giver) caused,
        // when they are a player, and a plain press's relay is its presser's (the
        // body it is raised on): its edits act as them [B6; the owner's Q35,
        // 2026-12-05].
        let caused_by = match &d.event {
            DispatchEvent::Use | DispatchEvent::Touch | DispatchEvent::Given => Some(user),
            DispatchEvent::Script(_) if d.pressed => Some(target),
            _ => None,
        };
        let used_by = match (caused_by, self.acts) {
            (Some(who), true) => {
                let g = self.actor_global(m);
                let r = b.call_fn(
                    FIND_PLAYER,
                    vec![l(who)],
                    &[ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64],
                );
                Some((g, [r[0], r[1], r[2], r[3]]))
            }
            _ => None,
        };
        let run = |b: &mut FnBuilder, h: &HandlerSig, label: u32, args: Vec<Operand>| {
            let with = h.params.first().map(|p| p.with.clone()).unwrap_or_default();
            let fits = self.has_components(b, frames, &with, l(handle), user);
            b.if_(l(fits), |b| {
                b.call(begin.clone(), vec![], &[ValTy::I32]);
                b.emit(Inst::Call {
                    callee: enter.clone(),
                    args: vec![i32c(label as i32), i64c(0)],
                    results: vec![],
                });
                let ctx = self.open_frames(b, frames, &d.reach, l(handle), l(target));
                let mut call_args = vec![l(ctx), l(target), l(target_id)];
                if let Some((lift, stack)) = &gift
                    && !h.params.is_empty()
                {
                    let held = b.call_fn(GIVEN_LIFT, lift.clone(), &[ValTy::I32])[0];
                    call_args.push(l(held));
                    call_args.extend(stack.iter().cloned());
                }
                call_args.extend(args);
                let acting = used_by.map(|(g, [found, peer, hi, lo])| {
                    (
                        g,
                        Self::run_player_to(g, b, l(found), [l(peer), l(hi), l(lo)]),
                    )
                });
                b.call_fn(&h.qualified, call_args, &[]);
                if let Some((g, before)) = acting {
                    b.emit(Inst::SetGlobal(g, l(before)));
                }
                Self::flush_frames(b, ctx);
                b.emit(Inst::Call {
                    callee: leave.clone(),
                    args: vec![i64c(0)],
                    results: vec![],
                });
                b.call(commit.clone(), vec![], &[ValTy::I32]);
                b.ret(vec![]);
            });
        };

        // A player's event goes to the handler for players; anything else's, or a
        // player's when there is none (or it doesn't fit), to the handler for
        // anything [D21].
        let script = matches!(d.event, DispatchEvent::Script(_) | DispatchEvent::From(..));
        let of_trait = matches!(d.event, DispatchEvent::Trait(_));
        if let (Some((h, label)), true) = (d.player, of_trait) {
            // A value of a trait's event that a `Player` filters, as of the mod's own
            // events: the handler runs when each such value is a player's body
            // [T7; P0503].
            let (args, found) = self.trait_values(&mut b, h, target, target_id, user);
            match found {
                Some(found) => b.if_(l(found), |b| run(b, h, label, args)),
                None => run(&mut b, h, label, args),
            }
        } else if let (Some((h, label)), true) = (d.player, script) {
            // A value of the mod's own event that a `Player` filters: the entity it
            // names is looked for among the players, and the handler runs when each
            // such value is one's body; else the handler for anything does
            // [T7; P0503].
            let (args, found) = self.script_values(m, &mut b, d, h, raiser, user, from);
            match found {
                Some(found) => b.if_(l(found), |b| run(b, h, label, args)),
                None => run(&mut b, h, label, args),
            }
        } else if let Some((h, label)) = d.player {
            // A gift's handler that names no giver is handed none.
            let names_giver = !given || h.params.len() >= 2;
            let r = b.call_fn(
                FIND_PLAYER,
                vec![l(user)],
                &[ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64],
            );
            b.if_(l(r[0]), |b| {
                let args = match names_giver {
                    true => vec![l(r[1]), l(r[2]), l(r[3]), l(user), l(user_id)],
                    false => vec![],
                };
                run(b, h, label, args);
            });
        }
        if let Some((h, label)) = d.other {
            let args = match &d.event {
                DispatchEvent::Use | DispatchEvent::Touch => vec![l(user), l(user_id)],
                // The giver, when the handler names one.
                DispatchEvent::Given if h.params.len() >= 2 => vec![l(user), l(user_id)],
                DispatchEvent::Given => vec![],
                // The item's key and the count.
                DispatchEvent::PickedUp => {
                    let count = b.un(UnOp::ExtendU, ValTy::I32, l(b.param(7)));
                    vec![l(b.param(5)), l(b.param(6)), l(count)]
                }
                // The victim's kind: an `Archetype?`, its tag then its key.
                DispatchEvent::Killed => vec![l(b.param(5)), l(b.param(6)), l(b.param(7))],
                // The zone's kind: an `Archetype?`, as a kill's victim's [item 657].
                DispatchEvent::ZoneEntered | DispatchEvent::ZoneLeft => {
                    vec![l(b.param(5)), l(b.param(6)), l(b.param(7))]
                }
                // A craft: the item's key and the count, as a pickup's [E16].
                DispatchEvent::Crafted => {
                    let count = b.un(UnOp::ExtendU, ValTy::I32, l(b.param(7)));
                    vec![l(b.param(5)), l(b.param(6)), l(count)]
                }
                // A block placed or broken: its type's key [E16].
                DispatchEvent::BlockPlaced | DispatchEvent::BlockBroken => {
                    vec![l(b.param(5)), l(b.param(6))]
                }
                // Why, when the handler names it: a case of `SettingsChange`.
                DispatchEvent::SettingsChanged if h.params.is_empty() => vec![],
                DispatchEvent::SettingsChanged => vec![l(b.param(5))],
                // A death: who did it, when the handler names it [base-lib-2].
                DispatchEvent::Vital(Vital::Died) => (6..9)
                    .take(3 * h.params.len().min(1))
                    .map(|i| l(b.param(i)))
                    .collect(),
                // A hit: the region, who did it and whether it killed, as many as
                // the handler names [the owner's decision 6].
                DispatchEvent::Vital(Vital::Hit) => {
                    let flat = [0, 2, 5, 6][h.params.len().min(3)];
                    (5..11).take(flat).map(|i| l(b.param(i))).collect()
                }
                // Damage and healing: the amount, who did it and what is left, as
                // many as the handler names [base-lib-2].
                DispatchEvent::Vital(_) => {
                    let flat = [0, 1, 4, 5][h.params.len().min(3)];
                    (5..10).take(flat).map(|i| l(b.param(i))).collect()
                }
                // `from` and `to`, as many as the handler names [H6].
                DispatchEvent::ActivityChanged | DispatchEvent::TargetChanged => (5..11)
                    .take(3 * h.params.len().min(2))
                    .map(|i| l(b.param(i)))
                    .collect(),
                // A script event's values: read from their bytes (`user` is where
                // they are), each into its flat values, in the handler's order. The
                // raiser of a placed thing's event goes first.
                DispatchEvent::Script(_) | DispatchEvent::From(..) => {
                    self.script_values(m, &mut b, d, h, raiser, user, from).0
                }
                DispatchEvent::Arrived => vec![],
                // The thing that raised a trait's event: the entity, as its
                // component that offers the trait, which `user` carries
                // [crossmod-1 E1].
                DispatchEvent::Trait(_) if h.params.is_empty() => vec![],
                // Then the event's values, read from their bytes in the handler's
                // order, as many as it names [trait events, 2026-12-04].
                DispatchEvent::Trait(_) => self.trait_values(&mut b, h, target, target_id, user).0,
                // As many as the handler names, by name: `away` the time, any other
                // the missed runs, as a block's [B5].
                DispatchEvent::CatchUp => h
                    .params
                    .iter()
                    .map(|p| match p.name == "away" {
                        true => l(b.param(6)),
                        false => l(b.param(5)),
                    })
                    .collect(),
            };
            run(&mut b, h, label, args);
        }
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// A trait's event's values for handler `h`: the thing that raised it (its
    /// entity, `target`, as its component that offers the trait, which `user`
    /// carries), then the event's values, read from their bytes (where the
    /// dispatch's sixth parameter says) in the handler's order, as many as it names
    /// [crossmod-1 E1; trait events, 2026-12-04]. A value a `Player` filters is read
    /// as the entity the event gives and handed on as the player whose body it is;
    /// with any such value, the local that says whether each was a player's body
    /// [T7; P0503].
    fn trait_values(
        &self,
        b: &mut FnBuilder,
        h: &HandlerSig,
        target: Local,
        target_id: Local,
        user: Local,
    ) -> (Vec<Operand>, Option<Local>) {
        let mut args = match patina_ir::lower::wide_things() {
            true => vec![l(target), l(user), l(target_id), i64c(0), i64c(0), i64c(0)],
            false => vec![l(target), l(target_id), l(user)],
        };
        let mut found: Option<Local> = None;
        let values = h.params.get(1..).unwrap_or_default();
        if values.is_empty() {
            return (args, found);
        }
        let p = b.un(UnOp::Wrap, ValTy::I64, l(b.param(5)));
        for param in values {
            let filtered = param.filter.is_some_and(Ty::is_narrowed);
            let ty = if filtered { self.entity } else { param.ty };
            let outs: Vec<Local> = patina_ir::lower::flat(ty)
                .into_iter()
                .map(|t| b.local(t))
                .collect();
            crate::wire::decode(b, ty, &outs, &mut 0, p);
            if filtered {
                let r = b.call_fn(
                    FIND_PLAYER,
                    vec![l(outs[0])],
                    &[ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64],
                );
                found = Some(match found {
                    Some(f) => b.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, l(f), l(r[0]))),
                    None => r[0],
                });
                args.extend([l(r[1]), l(r[2]), l(r[3]), l(outs[0]), l(outs[1])]);
            } else {
                args.extend(outs.into_iter().map(l));
            }
        }
        (args, found)
    }

    /// A script event's values for handler `h`: read from their bytes (`user` is
    /// where they are), each into its flat values, in the handler's order, the
    /// raiser of a placed thing's event first. A value a `Player` filters is read
    /// as the entity the event gives and handed on as the player whose body it is;
    /// with any such value, the local that says whether each was a player's body
    /// [T7; P0503].
    #[allow(clippy::too_many_arguments)]
    fn script_values(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        d: &UseDispatch<'_>,
        h: &HandlerSig,
        raiser: Option<Local>,
        user: Local,
        from: bool,
    ) -> (Vec<Operand>, Option<Local>) {
        let mut args: Vec<Operand> = raiser.iter().map(|r| l(*r)).collect();
        let mut found: Option<Local> = None;
        let values = &h.params[usize::from(from)..];
        if values.is_empty() {
            return (args, found);
        }
        let p = b.un(UnOp::Wrap, ValTy::I64, l(user));
        for param in values {
            let filtered = param.filter.is_some_and(Ty::is_narrowed);
            let ty = if filtered { self.entity } else { param.ty };
            let outs: Vec<Local> = patina_ir::lower::flat(ty)
                .into_iter()
                .map(|t| b.local(t))
                .collect();
            // A summed record's total stands for its summed value.
            let summing = self
                .sums_of(ty)
                .filter(|_| d.event.key().is_some_and(|k| self.summed_keys.contains(k)));
            match summing {
                Some(sums) => {
                    let g = self.sum_global(m);
                    let at = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
                    crate::wire::decode_summed(b, ty, &outs, &mut 0, p, &sums, at);
                }
                None => crate::wire::decode(b, ty, &outs, &mut 0, p),
            }
            if filtered {
                let r = b.call_fn(
                    FIND_PLAYER,
                    vec![l(outs[0])],
                    &[ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64],
                );
                found = Some(match found {
                    Some(f) => b.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, l(f), l(r[0]))),
                    None => r[0],
                });
                args.extend([l(r[1]), l(r[2]), l(r[3]), l(outs[0]), l(outs[1])]);
            } else {
                args.extend(outs.into_iter().map(l));
            }
        }
        (args, found)
    }

    /// `patina.remote.<Component>.<fn>(target, target_id, params…)`: a function of a
    /// component on another entity (`player.CoinPurse.earn(1)`), called inside the
    /// caller's run: the components it reaches are loaded from that entity, and
    /// written back when it succeeds. An entity without the component fails the run.
    #[allow(clippy::too_many_arguments)]
    pub fn remote_entry(
        &self,
        m: &mut Module,
        frames: &[Frame<'_>],
        component: usize,
        f: &patina_sema::items::FnSig,
        reach: &[usize],
        params: &[ValTy],
        results: &[ValTy],
        access: Option<&patina_sema::access::Access>,
    ) -> Result<Function, String> {
        // What the function touches: the parts read, and the ones written back.
        let touch = match access {
            Some(a) => crate::frames::Touch::of(frames, a),
            None => crate::frames::Touch::all(frames),
        };
        let name = patina_ir::remote_entry(&f.qualified);
        let mut ps = vec![ValTy::I64, ValTy::I64];
        ps.extend_from_slice(params);
        let mut b = FnBuilder::new(name, ps, results.to_vec());
        let (target, target_id) = (b.param(0), b.param(1));
        let bundle = l(b.set(ValTy::I32, Expr::Op(Operand::Global(self.bundle_global))));
        let why = format!("the entity has no {}", frames[component].component.name);
        let (wp, wl) = (m.data(why.as_bytes().to_vec()), why.len() as i32);
        // An entity a paused call kept, which left the world while the call waited
        // (`task_rt::GONE`): said as that, where the call first asks for it. Only
        // a mod that keeps an entity across a wait can meet one.
        let keeps = m
            .functions
            .iter()
            .any(|f| crate::calls(&f.body, patina_ir::lower::task_rt::AGAIN));
        let gone = "the entity is gone: it left the world while this call waited";
        let gone = keeps.then(|| (m.data(gone.as_bytes().to_vec()), gone.len() as i32));
        for &c in reach {
            let present = self.carries(&mut b, frames, c, bundle.clone(), l(target));
            let absent = b.un(UnOp::Eqz, ValTy::I32, l(present));
            b.if_(l(absent), |b| {
                if let Some((gp, gl)) = gone {
                    let left = b.bin64(BinOp::Eq, l(target), i64c(patina_ir::lower::task_rt::GONE));
                    b.if_(l(left), |b| {
                        b.call_fn(
                            crate::glue_ext::FAIL_HERE,
                            vec![Operand::Data(gp), i32c(gl)],
                            &[],
                        );
                    });
                }
                b.call_fn(
                    crate::glue_ext::FAIL_HERE,
                    vec![Operand::Data(wp), i32c(wl)],
                    &[],
                );
            });
        }
        let ctx =
            self.open_frames_touching(&mut b, frames, reach, &touch, bundle.clone(), l(target));
        let mut args = vec![l(ctx), l(target), l(target_id)];
        args.extend((0..params.len()).map(|i| l(b.param(2 + i))));
        let r = b.call_fn(&f.qualified, args, results);
        // A function that changes nothing has nothing to write back.
        if touch.writes_any(reach) {
            let ok = match f.fails {
                Some(_) => b.bin32(BinOp::Eq, l(r[0]), i32c(-1)),
                None => b.set(ValTy::I32, Expr::Op(i32c(1))),
            };
            b.if_(l(ok), |b| self.flush_touched(b, reach, &touch, ctx));
        }
        b.ret(r.into_iter().map(l).collect());
        Ok(b.finish())
    }

    // ---- exports -------------------------------------------------------------------------

    /// The engine's entry points: `declarations`, `start`, `run-system` (for a mod
    /// that declares a system, on either side: the engine calls it for no other), and
    /// a post-return for each that drops the call's heap.
    pub fn exports(
        &self,
        m: &mut Module,
        declarations: Vec<u8>,
        systems: &[&str],
        client: &[&str],
    ) -> Result<(), String> {
        let v = &self.resolved.version;
        let lifecycle = format!("manifold:core/plugin-lifecycle@{v}");
        let systems_if = format!("manifold:ecs/plugin-systems@{v}");
        let decl_len = declarations.len() as i32;
        let decl = m.data(declarations);

        let sig = abi::export_sig(self.types.resolve, &lifecycle, "declarations")?;
        let mut b = FnBuilder::new(
            "patina.export.declarations",
            sig.params.clone(),
            sig.results.clone(),
        );
        let rp = Self::alloc(&mut b, 8, 4);
        b.store(MemTy::I32, l(rp), 0, Operand::Data(decl));
        b.store(MemTy::I32, l(rp), 4, i32c(decl_len));
        b.ret(vec![l(rp)]);
        let mut fns = vec![(sig.module.clone(), b.finish())];

        let sig = abi::export_sig(self.types.resolve, &lifecycle, "start")?;
        let ret = self.types.result_of(&lifecycle, "start")?;
        let mut b = FnBuilder::new(
            "patina.export.start",
            sig.params.clone(),
            sig.results.clone(),
        );
        // A mod with client systems keeps the side it was started on: the context's
        // last byte (`StartContext`'s `side`, 1 for a client) [P6; rung 14].
        let side = (!client.is_empty()).then(|| self.client_state(m).side);
        if let Some(side) = side {
            let (ptr, len) = (b.param(0), b.param(1));
            let last = b.bin32(BinOp::Add, l(ptr), l(len));
            let last = b.bin32(BinOp::Sub, l(last), i32c(1));
            let some = b.bin32(BinOp::GtS, l(len), i32c(0));
            b.if_(l(some), |b| {
                let s = b.load(MemTy::U8, l(last), 0);
                b.emit(Inst::SetGlobal(side, l(s)));
            });
        }
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(4), 8);
        b.store(MemTy::U8, l(rp), 0, i32c(0));
        b.ret(vec![l(rp)]);
        fns.push((sig.module.clone(), b.finish()));

        if systems.is_empty() && client.is_empty() {
            return self.finish_exports(m, fns);
        }
        let sig = abi::export_sig(self.types.resolve, &systems_if, "run-system")?;
        let ret = self.types.result_of(&systems_if, "run-system")?;
        let mut b = FnBuilder::new(
            "patina.export.run_system",
            sig.params.clone(),
            sig.results.clone(),
        );
        let (id, handle) = (b.param(0), b.param(1));
        let dispatch = |b: &mut FnBuilder, systems: &[&str]| {
            for (k, name) in systems.iter().enumerate() {
                let is = b.bin32(BinOp::Eq, l(id), i32c(k as i32));
                b.if_(l(is), |b| {
                    b.call_fn(name, vec![l(handle)], &[]);
                });
            }
        };
        match side {
            // Each side numbers its own manifest's systems from 0.
            Some(side) => {
                let on_client = b.set(ValTy::I32, Expr::Op(Operand::Global(side)));
                b.if_else(
                    l(on_client),
                    |b| dispatch(b, client),
                    |b| dispatch(b, systems),
                );
            }
            None => dispatch(&mut b, systems),
        }
        // The bundle is lent for the call: the guest gives the borrow back before it
        // returns, as the canonical ABI requires.
        let bundle_if = format!("manifold:ecs/resource-bundle@{v}");
        let drop = patina_ir::Import {
            module: bundle_if.clone(),
            name: "[resource-drop]resource-bundle-handle".into(),
            params: vec![ValTy::I32],
            results: vec![],
        };
        m.import(drop.clone());
        b.emit(Inst::Call {
            callee: Callee::Import {
                module: drop.module,
                name: drop.name,
            },
            args: vec![l(handle)],
            results: vec![],
        });
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(4), 8);
        b.store(MemTy::U8, l(rp), 0, i32c(0));
        b.ret(vec![l(rp)]);
        fns.push((sig.module.clone(), b.finish()));
        self.finish_exports(m, fns)
    }

    /// The exports `fns`, each with the post-return that drops the call's heap, and
    /// `cabi_realloc`.
    fn finish_exports(&self, m: &mut Module, fns: Vec<(String, Function)>) -> Result<(), String> {
        let mut post = FnBuilder::new(POST, vec![ValTy::I32], vec![]);
        post.call_fn(runtime::RESET, vec![], &[]);
        post.ret(vec![]);
        m.functions.push(post.finish());

        for (name, f) in fns {
            m.exports.push(Export {
                name: name.clone(),
                func: f.name.clone(),
            });
            m.exports.push(Export {
                name: format!("cabi_post_{name}"),
                func: POST.into(),
            });
            m.functions.push(f);
        }
        m.exports.push(Export {
            name: runtime::REALLOC.into(),
            func: runtime::REALLOC.into(),
        });
        Ok(())
    }

    pub fn find_player_fn(&self, m: &mut Module) -> Result<Function, String> {
        self.find_player(m)
    }
}

/// Add a helper several builders ask for (a codec's skip function, a runtime
/// function): the first one stands. Anything else is pushed as it is, and two of
/// one name then fail the build in `patina_wasm::assemble`.
pub(crate) fn add_once(m: &mut Module, f: Function) {
    if m.function(&f.name).is_none() {
        m.functions.push(f);
    }
}

pub fn dispatch_name(frame: &Frame<'_>, event: &DispatchEvent) -> String {
    let c = &frame.component.name;
    match event {
        DispatchEvent::Use => format!("patina.dispatch.{c}.use"),
        DispatchEvent::Touch => format!("patina.dispatch.{c}.touch"),
        DispatchEvent::Script(k) => format!("patina.dispatch.{c}.on.{k}"),
        DispatchEvent::From(k, setting) => format!("patina.dispatch.{c}.on.{k}.from.{setting}"),
        DispatchEvent::Arrived => format!("patina.dispatch.{c}.arrived"),
        DispatchEvent::Given => format!("patina.dispatch.{c}.given"),
        DispatchEvent::PickedUp => format!("patina.dispatch.{c}.picked_up"),
        DispatchEvent::Killed => format!("patina.dispatch.{c}.killed"),
        DispatchEvent::Crafted => format!("patina.dispatch.{c}.crafted"),
        DispatchEvent::BlockPlaced => format!("patina.dispatch.{c}.block_placed"),
        DispatchEvent::BlockBroken => format!("patina.dispatch.{c}.block_broken"),
        DispatchEvent::ZoneEntered => format!("patina.dispatch.{c}.zone_entered"),
        DispatchEvent::ZoneLeft => format!("patina.dispatch.{c}.zone_left"),
        DispatchEvent::SettingsChanged => format!("patina.dispatch.{c}.settings_changed"),
        DispatchEvent::ActivityChanged => format!("patina.dispatch.{c}.activity_changed"),
        DispatchEvent::TargetChanged => format!("patina.dispatch.{c}.target_changed"),
        DispatchEvent::Vital(v) => format!("patina.dispatch.{c}.{}", v.word()),
        DispatchEvent::Trait(k) => format!("patina.dispatch.{c}.trait.{k}"),
        DispatchEvent::CatchUp => format!("patina.dispatch.{c}.catch_up"),
    }
}

/// `patina.emit.<Component>.<event>(subject, values…)`: raise an event that carries
/// values.
pub fn emit_name(component: &str, event: &str) -> String {
    format!("patina.emit.{component}.{event}")
}

/// `patina.emit_trait.<Component>.<event>(subject)`: the events of the traits a
/// component offers that promise `event`, raised on its entity (by lasting id)
/// [crossmod-1 E1].
pub fn emit_trait_name(component: &str, event: &str) -> String {
    format!("patina.emit_trait.{component}.{event}")
}

pub fn decode_name(mod_id: &str, part: &Part) -> String {
    format!("patina.part.decode.{}", part.key(mod_id))
}

pub fn encode_name(mod_id: &str, part: &Part) -> String {
    format!("patina.part.encode.{}", part.key(mod_id))
}

impl Glue<'_> {
    /// How the mod's text is made for each reader, as its starting values need it
    /// (a literal's message) [C11; screens-text-1].
    pub(crate) fn text_form(&self) -> Option<patina_ir::text::TextForm> {
        crate::text_form_of(self.bundle, &self.resolved.plain_key, self.mod_id, None)
    }
}
